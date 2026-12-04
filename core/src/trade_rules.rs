use std::collections::{HashMap, HashSet};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::data::{AppSettings, InventoryItem};

/// Normalizes a `market_hash_name` for case-insensitive blacklist/whitelist comparison.
pub fn normalize_rule_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Returns true when the item matches `locked_asset_ids` or `locked_market_hash_names` (Blacklist).
pub fn is_item_locked(item: &InventoryItem, settings: &AppSettings) -> bool {
    if !item.asset_id.is_empty()
        && settings
            .locked_asset_ids
            .iter()
            .any(|id| id == &item.asset_id)
    {
        return true;
    }
    let norm = normalize_rule_key(&item.market_hash_name);
    if norm.is_empty() {
        return false;
    }
    settings
        .locked_market_hash_names
        .iter()
        .any(|locked| normalize_rule_key(locked) == norm)
}

/// Returns true when the item's `market_hash_name` is in `whitelist_market_hash_names`.
pub fn is_item_whitelisted(item: &InventoryItem, settings: &AppSettings) -> bool {
    let norm = normalize_rule_key(&item.market_hash_name);
    if norm.is_empty() {
        return false;
    }
    settings
        .whitelist_market_hash_names
        .iter()
        .any(|w| normalize_rule_key(w) == norm)
}

/// Returns true when the item is tradable, NOT locked/blacklisted, and (if Whitelist is active)
/// present in the whitelist.
pub fn is_item_allowed_for_trade(item: &InventoryItem, settings: &AppSettings) -> bool {
    if !item.tradable || is_item_locked(item, settings) {
        return false;
    }
    if settings.whitelist_enabled && !is_item_whitelisted(item, settings) {
        return false;
    }
    true
}

/// Toggles `market_hash_name` inside `settings.locked_market_hash_names`.
/// Returns `true` if now locked, `false` if unlocked.
pub fn toggle_locked_name(settings: &mut AppSettings, market_hash_name: &str) -> bool {
    let norm = normalize_rule_key(market_hash_name);
    if norm.is_empty() {
        return false;
    }
    if let Some(pos) = settings
        .locked_market_hash_names
        .iter()
        .position(|x| normalize_rule_key(x) == norm)
    {
        settings.locked_market_hash_names.remove(pos);
        false
    } else {
        settings
            .locked_market_hash_names
            .push(market_hash_name.trim().to_string());
        true
    }
}

/// Toggles `market_hash_name` inside `settings.whitelist_market_hash_names`.
/// Returns `true` if now whitelisted, `false` if removed.
pub fn toggle_whitelist_name(settings: &mut AppSettings, market_hash_name: &str) -> bool {
    let norm = normalize_rule_key(market_hash_name);
    if norm.is_empty() {
        return false;
    }
    if let Some(pos) = settings
        .whitelist_market_hash_names
        .iter()
        .position(|x| normalize_rule_key(x) == norm)
    {
        settings.whitelist_market_hash_names.remove(pos);
        false
    } else {
        settings
            .whitelist_market_hash_names
            .push(market_hash_name.trim().to_string());
        true
    }
}

/// Result of scanning tradable inventory items for excess duplicate copies.
#[derive(Debug, Clone, Default)]
pub struct DuplicateCatchReport {
    pub duplicate_asset_ids: Vec<String>,
    pub distinct_duplicate_names: usize,
    pub excess_copy_count: usize,
    pub excluded_locked_count: usize,
}

/// Scans `items` on a single alt account for duplicate `market_hash_name` groups.
/// Keeps at least `keep_min_copies` per `market_hash_name` (minimum 1) on the alt account
/// (subtracting any existing copies in `target_items` only when `keep_min_copies == 0` is unsupported,
/// so at least `keep_min_copies.max(1)` copies remain in each alt inventory as requested).
/// Locked items and non-whitelisted items (when Whitelist is enabled) are strictly excluded.
pub fn find_duplicate_items_for_account(
    items: &[InventoryItem],
    settings: &AppSettings,
    keep_min_copies: usize,
) -> DuplicateCatchReport {
    let keep = keep_min_copies.max(1);
    let mut excluded_locked_count = 0usize;
    let mut grouped: HashMap<String, Vec<&InventoryItem>> = HashMap::new();

    for it in items {
        if !it.tradable {
            continue;
        }
        if is_item_locked(it, settings) {
            excluded_locked_count += 1;
            continue;
        }
        if settings.whitelist_enabled && !is_item_whitelisted(it, settings) {
            continue;
        }
        let key = normalize_rule_key(&it.market_hash_name);
        if key.is_empty() {
            continue;
        }
        grouped.entry(key).or_default().push(it);
    }

    let mut report = DuplicateCatchReport {
        excluded_locked_count,
        ..Default::default()
    };
    let mut seen_ids: HashSet<String> = HashSet::new();

    for (_name, group) in grouped {
        let total_copies: usize = group.iter().map(|it| (it.amount.max(1)) as usize).sum();
        if total_copies <= keep {
            continue;
        }
        let excess_needed = total_copies - keep;
        let mut collected_for_group = 0usize;
        // Iterate from the back so earlier/primary copies stay untouched first
        for it in group.iter().rev() {
            if collected_for_group >= excess_needed {
                break;
            }
            if !it.asset_id.is_empty() && seen_ids.insert(it.asset_id.clone()) {
                report.duplicate_asset_ids.push(it.asset_id.clone());
                collected_for_group += (it.amount.max(1)) as usize;
            }
        }
        if collected_for_group > 0 {
            report.distinct_duplicate_names += 1;
            report.excess_copy_count += collected_for_group;
        }
    }

    report
}

/// Runs duplicate item detection across multiple alt account inventories, aggregating excess asset IDs.
pub fn collect_duplicates_across_accounts(
    alt_inventories: &[&[InventoryItem]],
    settings: &AppSettings,
    keep_min_copies: usize,
) -> DuplicateCatchReport {
    let mut combined = DuplicateCatchReport::default();
    for inv in alt_inventories {
        let sub = find_duplicate_items_for_account(inv, settings, keep_min_copies);
        combined.duplicate_asset_ids.extend(sub.duplicate_asset_ids);
        combined.distinct_duplicate_names += sub.distinct_duplicate_names;
        combined.excess_copy_count += sub.excess_copy_count;
        combined.excluded_locked_count += sub.excluded_locked_count;
    }
    combined
}

/// Splits `items` into bounded trade offer chunks (`1..=255`).
pub fn plan_trade_chunks(items: &[InventoryItem], chunk_size: usize) -> Vec<Vec<InventoryItem>> {
    if items.is_empty() {
        return Vec::new();
    }
    let cap = chunk_size.clamp(1, 255);
    items.chunks(cap).map(|c| c.to_vec()).collect()
}

/// Computes inter-chunk delay or retry backoff with deterministic sub-millisecond jitter
/// to stay friendly with Steam's tradeoffer rate limits and 429/401 protection.
pub fn compute_chunk_delay(chunk_index: usize, retry_attempt: u32) -> Duration {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or(137);
    let jitter_ms = (nanos
        .wrapping_mul(31)
        .wrapping_add((chunk_index as u64) * 97))
        % 550;
    if retry_attempt == 0 {
        Duration::from_millis(1150 + jitter_ms)
    } else {
        let exp = 1u64 << retry_attempt.min(4);
        Duration::from_millis(2000 * exp + jitter_ms)
    }
}

/// Aggregated summary returned/logged after a multi-chunk consolidation batch finishes.
#[derive(Debug, Clone, Default)]
pub struct ChunkBatchSummary {
    pub total_chunks: usize,
    pub succeeded_chunks: usize,
    pub failed_chunks: usize,
    pub total_items_sent: usize,
}

impl ChunkBatchSummary {
    pub fn record_chunk(&mut self, succeeded: bool, item_count: usize) {
        self.total_chunks += 1;
        if succeeded {
            self.succeeded_chunks += 1;
            self.total_items_sent += item_count;
        } else {
            self.failed_chunks += 1;
        }
    }
}

/// Per-game Steam Trading Card set & Gem conversion advisor summary across alt/selected inventories.
#[derive(Debug, Clone)]
pub struct BadgeGemSummary {
    pub game_name: String,
    pub total_cards: usize,
    pub unique_cards: usize,
    pub duplicate_cards: usize,
    pub gem_candidates: usize,
}

/// Summarizes Trading Card sets and identifies very-low-value duplicates better suited for Steam Gems.
pub fn summarize_badge_sets_and_gems(
    inventories: &[&[InventoryItem]],
    gem_threshold_usd: f64,
) -> Vec<BadgeGemSummary> {
    let mut by_game: HashMap<String, (usize, HashSet<String>, usize)> = HashMap::new();
    for inv in inventories {
        for it in *inv {
            let t = it.item_type.to_lowercase();
            let is_card = it.app_id == 753
                && (t.contains("card") || t.contains("kart") || t.contains("карточ"));
            if !is_card {
                continue;
            }
            let game_key = if it.game_name.trim().is_empty() || it.game_name == "Steam" {
                it.market_hash_name
                    .split('-')
                    .next()
                    .unwrap_or("Steam Cards")
                    .trim()
                    .to_string()
            } else {
                it.game_name.trim().to_string()
            };
            let qty = (it.amount.max(1)) as usize;
            let entry = by_game
                .entry(game_key)
                .or_insert_with(|| (0, HashSet::new(), 0));
            entry.0 += qty;
            let hash = normalize_rule_key(&it.market_hash_name);
            if !hash.is_empty() {
                entry.1.insert(hash);
            }
            if let Some(p) = it.market_price {
                if p <= gem_threshold_usd {
                    entry.2 += qty;
                }
            }
        }
    }

    let mut out: Vec<BadgeGemSummary> = by_game
        .into_iter()
        .map(|(game_name, (total_cards, uniq, gem_candidates))| {
            let unique_cards = uniq.len();
            let duplicate_cards = total_cards.saturating_sub(unique_cards);
            BadgeGemSummary {
                game_name,
                total_cards,
                unique_cards,
                duplicate_cards,
                gem_candidates,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        b.duplicate_cards
            .cmp(&a.duplicate_cards)
            .then_with(|| a.game_name.cmp(&b.game_name))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_item(id: &str, name: &str, tradable: bool) -> InventoryItem {
        InventoryItem {
            asset_id: id.to_string(),
            name: name.to_string(),
            market_hash_name: name.to_string(),
            tradable,
            amount: 1,
            app_id: 753,
            ..Default::default()
        }
    }

    #[test]
    fn test_blacklist_and_whitelist_rules() {
        let mut settings = AppSettings::default();
        let ak = sample_item("1", "AK-47 | Redline (Field-Tested)", true);
        let card = sample_item("2", "Gordon Freeman", true);
        let untradable = sample_item("3", "Badge Item", false);

        assert!(is_item_allowed_for_trade(&ak, &settings));
        assert!(!is_item_allowed_for_trade(&untradable, &settings));

        // Lock AK-47 via Blacklist
        assert!(toggle_locked_name(
            &mut settings,
            "AK-47 | Redline (Field-Tested)"
        ));
        assert!(is_item_locked(&ak, &settings));
        assert!(!is_item_allowed_for_trade(&ak, &settings));
        assert!(is_item_allowed_for_trade(&card, &settings));

        // Enable Whitelist for cards only
        settings.whitelist_enabled = true;
        assert!(!is_item_allowed_for_trade(&card, &settings));
        assert!(toggle_whitelist_name(&mut settings, "Gordon Freeman"));
        assert!(is_item_allowed_for_trade(&card, &settings));

        // Even if AK is whitelisted, Blacklist lock still overrides and blocks it
        assert!(toggle_whitelist_name(
            &mut settings,
            "AK-47 | Redline (Field-Tested)"
        ));
        assert!(!is_item_allowed_for_trade(&ak, &settings));
    }

    #[test]
    fn test_duplicate_catcher_keeps_min_copies_and_skips_locked() {
        let mut settings = AppSettings::default();
        toggle_locked_name(&mut settings, "Locked Crate");

        let items = vec![
            sample_item("a1", "Card Alpha", true),
            sample_item("a2", "Card Alpha", true),
            sample_item("a3", "Card Alpha", true),
            sample_item("b1", "Card Beta", true),
            sample_item("l1", "Locked Crate", true),
            sample_item("l2", "Locked Crate", true),
        ];

        let rep1 = find_duplicate_items_for_account(&items, &settings, 1);
        assert_eq!(rep1.distinct_duplicate_names, 1);
        assert_eq!(rep1.excess_copy_count, 2);
        assert_eq!(rep1.excluded_locked_count, 2);
        assert_eq!(rep1.duplicate_asset_ids.len(), 2);

        let rep2 = find_duplicate_items_for_account(&items, &settings, 2);
        assert_eq!(rep2.excess_copy_count, 1);
        assert_eq!(rep2.duplicate_asset_ids, vec!["a3".to_string()]);
    }

    #[test]
    fn test_chunking_splits_cleanly() {
        let items: Vec<InventoryItem> = (0..125)
            .map(|i| sample_item(&i.to_string(), &format!("Item {}", i), true))
            .collect();
        let chunks = plan_trade_chunks(&items, 50);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].len(), 50);
        assert_eq!(chunks[1].len(), 50);
        assert_eq!(chunks[2].len(), 25);
    }
}
