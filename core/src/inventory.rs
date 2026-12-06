use crate::data::{ActiveDropGame, InventoryItem, PriceHistory, SellStrategy};
use crate::discord::notify_card_drop;
use crate::logger;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Placeholder for the desktop egui repaint handle.
///
/// The shared core stays UI-agnostic: Android callers pass `None` and the
/// foreground-service notification is refreshed by the Java service. Keeping
/// the same call sites means the desktop UI can later provide a real adapter
/// without changing the inventory logic.
#[derive(Clone, Default)]
pub struct UiContext;

impl UiContext {
    pub fn request_repaint(&self) {}
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AccountInventoryInfo {
    pub steam_id: u64,
    pub total_items: usize,
    pub card_count: usize,
    pub cs2_items: usize,
    pub tf2_items: usize,
    pub estimated_value_str: String,
    pub last_checked: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardDropEvent {
    pub timestamp: String,
    pub username: String,
    pub game_name: String,
    pub card_name: String,
    pub market_price: String,
}

static CARD_DROPS: OnceLock<Mutex<Vec<CardDropEvent>>> = OnceLock::new();

pub fn record_card_drop(event: CardDropEvent) {
    let drops = CARD_DROPS.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut lock) = drops.lock() {
        lock.push(event.clone());
        if lock.len() > 100 {
            lock.remove(0);
        }
    }

    // Yerel (Android) sistem bildirimi + Discord webhook
    crate::notifications::notify_card_drop(
        &event.username,
        &event.game_name,
        &event.card_name,
        &event.market_price,
    );

    // Discord webhook bildirimi
    notify_card_drop(
        &event.username,
        &event.game_name,
        &event.card_name,
        &event.market_price,
    );
}

pub fn get_recent_card_drops() -> Vec<CardDropEvent> {
    let drops = CARD_DROPS.get_or_init(|| Mutex::new(Vec::new()));
    drops.lock().map(|l| l.clone()).unwrap_or_default()
}

/// Kart dÃ¼ÅŸÃ¼ÅŸ geÃ§miÅŸini CSV olarak dÄ±ÅŸa aktarÄ±r
pub fn export_card_drops_csv(path: &std::path::Path) -> Result<(), String> {
    let drops = get_recent_card_drops();
    if drops.is_empty() {
        return Err("DÄ±ÅŸa aktarÄ±lacak kart dÃ¼ÅŸÃ¼ÅŸ kaydÄ± bulunamadÄ±.".to_string());
    }
    let mut csv = String::from("timestamp,username,game_name,card_name,market_price\n");
    for drop in &drops {
        csv.push_str(&format!(
            "{},{},{},{},{}\n",
            drop.timestamp, drop.username, drop.game_name, drop.card_name, drop.market_price
        ));
    }
    std::fs::write(path, csv)
        .map(|_| ())
        .map_err(|e| format!("Kart dÃ¼ÅŸÃ¼ÅŸ CSV dÄ±ÅŸa aktarma hatasÄ±: {}", e))
}

static INVENTORY_CACHE: OnceLock<Mutex<HashMap<u64, AccountInventoryInfo>>> = OnceLock::new();
#[derive(Serialize, Deserialize, Clone)]
struct CachedInventory {
    items: Vec<InventoryItem>,
    fetched_at: u64,
}

static DETAILED_INVENTORY_CACHE: OnceLock<Mutex<HashMap<u64, CachedInventory>>> = OnceLock::new();
static ACTIVE_DROPS_CACHE: OnceLock<Mutex<HashMap<u64, Vec<ActiveDropGame>>>> = OnceLock::new();
/// Consecutive empty responses per (steam_id, app_id, context_id) plus the time
/// the streak started. Steam occasionally answers with an empty 200 payload
/// while throttling; a couple of those must never wipe the last known count.
static ZERO_STREAKS: OnceLock<Mutex<HashMap<(u64, u32, u32), (u32, Instant)>>> = OnceLock::new();

fn zero_streaks() -> &'static Mutex<HashMap<(u64, u32, u32), (u32, Instant)>> {
    ZERO_STREAKS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn get_cache() -> &'static Mutex<HashMap<u64, AccountInventoryInfo>> {
    INVENTORY_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn get_account_inventory(steam_id: u64) -> Option<AccountInventoryInfo> {
    let cached = get_cache()
        .lock()
        .ok()
        .and_then(|c| c.get(&steam_id).cloned());
    if cached
        .as_ref()
        .map(|info| info.total_items > 0)
        .unwrap_or(false)
    {
        return cached;
    }

    // The count poll can be throttled while the detailed cache still holds the
    // real items. Derive the summary from that cache instead of showing zeros.
    let items = get_cached_detailed_inventory(steam_id);
    if items.is_empty() {
        return cached;
    }
    let total_items: usize = items.iter().map(|item| item.amount.max(1) as usize).sum();
    let card_count = items.iter().filter(|item| item.app_id == 753).count();
    let cs2_items = items.iter().filter(|item| item.app_id == 730).count();
    let tf2_items = items.iter().filter(|item| item.app_id == 440).count();
    let value: f64 = items
        .iter()
        .filter_map(|item| {
            item.market_price
                .map(|price| price * f64::from(item.amount.max(1)))
        })
        .sum();
    Some(AccountInventoryInfo {
        steam_id,
        total_items,
        card_count,
        cs2_items,
        tf2_items,
        estimated_value_str: if value > 0.0 {
            format!("{value:.2}")
        } else {
            String::new()
        },
        last_checked: cached.map(|info| info.last_checked).unwrap_or_default(),
    })
}

fn get_detailed_cache() -> &'static Mutex<HashMap<u64, CachedInventory>> {
    DETAILED_INVENTORY_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Load inventory cache from disk on app startup. Call this once during initialization.
pub fn init_inventory_cache_from_disk() {
    let loaded = load_inventory_cache_from_disk();
    if !loaded.is_empty() {
        if let Ok(mut c) = get_detailed_cache().lock() {
            *c = loaded;
        }
    }
    // Counts are kept separately so the dashboard can show the last known
    // totals immediately after a restart, before the delayed first check runs.
    let counts = load_inventory_counts_from_disk();
    if !counts.is_empty() {
        if let Ok(mut c) = get_cache().lock() {
            *c = counts;
        }
    }
}

pub fn get_cached_detailed_inventory(steam_id: u64) -> Vec<InventoryItem> {
    let cache = DETAILED_INVENTORY_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(c) = cache.lock() {
        if let Some(ci) = c.get(&steam_id) {
            // SÃ¼resi dolmuÅŸsa bile eskisini dÃ¶ndÃ¼r (boÅŸ gÃ¶rÃ¼nmemesi iÃ§in),
            // ancak iÅŸlemciye sinyal vermek iÃ§in yeni veri Ã§ekilmeli.
            return ci.items.clone();
        }
    }
    Vec::new()
}

pub fn set_cached_detailed_inventory(steam_id: u64, items: Vec<InventoryItem>) {
    let cache = DETAILED_INVENTORY_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut c) = cache.lock() {
        c.insert(
            steam_id,
            CachedInventory {
                items,
                fetched_at: current_unix_secs(),
            },
        );
        let _ = save_inventory_cache_to_disk(&*c);
    }
}

/// Maksimum cache'lenen hesap sayÄ±sÄ± (bellek korumasÄ± iÃ§in)
const MAX_CACHED_ACCOUNTS: usize = 50;

/// Cache boyutunu sÄ±nÄ±rlar: en eski hesaplarÄ± Ã§Ä±karÄ±r.
pub fn prune_inventory_cache() {
    let cache = DETAILED_INVENTORY_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut c) = cache.lock() {
        if c.len() > MAX_CACHED_ACCOUNTS {
            // En eski fetched_at'ye sahip hesaplarÄ± Ã§Ä±kar
            let mut entries: Vec<(u64, u64)> =
                c.iter().map(|(sid, ci)| (*sid, ci.fetched_at)).collect();
            entries.sort_by_key(|(_, t)| *t);
            let to_remove = entries.len().saturating_sub(MAX_CACHED_ACCOUNTS);
            for (sid, _) in entries.iter().take(to_remove) {
                c.remove(sid);
            }
        }
    }
}

/// Cache'i zorla geÃ§ersiz kÄ±lar (yeni bir ÅŸey geldiÄŸinde Ã§aÄŸrÄ±lmalÄ±)
pub fn invalidate_inventory_cache(steam_id: u64) {
    let cache = DETAILED_INVENTORY_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut c) = cache.lock() {
        c.remove(&steam_id);
    }
}

pub fn get_cached_active_drops(steam_id: u64) -> Vec<ActiveDropGame> {
    let cache = ACTIVE_DROPS_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    cache
        .lock()
        .ok()
        .and_then(|c| c.get(&steam_id).cloned())
        .unwrap_or_default()
}

pub fn set_cached_active_drops(steam_id: u64, drops: Vec<ActiveDropGame>) {
    let cache = ACTIVE_DROPS_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut c) = cache.lock() {
        c.insert(steam_id, drops);
    }
}

/// Shrinks internal caches and trims oversized price history to keep RAM low.
pub fn prune_caches() {
    prune_inventory_cache();
    if let Ok(mut c) = get_live_price_cache().lock() {
        // Never wipe fetched prices entirely: keep the most recent 5000 and
        // only trim older entries when the cache grows very large.
        const MAX_PRICE_CACHE: usize = 5000;
        if c.len() > MAX_PRICE_CACHE {
            let mut entries: Vec<((u32, String), u64)> =
                c.iter().map(|(k, v)| (k.clone(), v.fetched_ts)).collect();
            entries.sort_by(|a, b| b.1.cmp(&a.1));
            let keep: std::collections::HashSet<(u32, String)> = entries
                .into_iter()
                .take(MAX_PRICE_CACHE)
                .map(|(k, _)| k)
                .collect();
            c.retain(|k, _| keep.contains(k));
        }
        c.shrink_to_fit();
    }
    if let Ok(mut c) = get_detailed_cache().lock() {
        for v in c.values_mut() {
            v.items.shrink_to_fit();
        }
        c.shrink_to_fit();
    }
    if let Ok(mut c) = get_cache().lock() {
        c.shrink_to_fit();
    }
    if let Some(drops) = CARD_DROPS.get() {
        if let Ok(mut l) = drops.lock() {
            if l.len() > 50 {
                let drain_n = l.len() - 50;
                l.drain(0..drain_n);
            }
            l.shrink_to_fit();
        }
    }
}

/// Returns the amount the seller actually receives when the buyer pays
/// `gross`. Steam charges a 5% Steam fee plus a 10% publisher fee, each with a
/// minimum of $0.01. The old flat-15% estimate over-reported the seller share
/// for cheap items: a $0.06 buyer price returns $0.04, not $0.05. Listing at
/// the wrong cent value made "undercut" reprices land above the lowest price.
pub fn calculate_seller_receives(gross: f64) -> f64 {
    let buyer_cents = (gross * 100.0).round().max(1.0) as u64;
    seller_cents_for_buyer_price(buyer_cents) as f64 / 100.0
}

fn steam_fee_cents(seller_cents: u64) -> u64 {
    let steam_fee = ((seller_cents as f64 * 0.05).floor() as u64).max(1);
    let publisher_fee = ((seller_cents as f64 * 0.10).floor() as u64).max(1);
    steam_fee + publisher_fee
}

/// Inverts the Steam fee formula: finds the largest seller share whose buyer
/// price (`seller + fees`) does not exceed `buyer_cents`.
fn seller_cents_for_buyer_price(buyer_cents: u64) -> u64 {
    if buyer_cents <= 3 {
        return 1;
    }
    let mut lo = 1u64;
    let mut hi = buyer_cents.saturating_sub(2);
    while lo < hi {
        let mid = lo + (hi - lo + 1) / 2;
        if mid + steam_fee_cents(mid) <= buyer_cents {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

/// Helper to build HTTP client with optional proxy.
///
/// When the account has no explicit proxy configured we must bypass system /
/// environment proxies (`HTTP_PROXY`, `HTTPS_PROXY`). On machines running a
/// local VPN/proxy client (e.g. `127.0.0.1:18120`) reqwest silently routes
/// Steam Market calls through that shared exit IP, which Steam answers with
/// HTTP 429 even though the real connection works fine.
fn build_http_client(proxy_url: Option<String>) -> reqwest::Client {
    let custom_proxy = proxy_url
        .as_ref()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty());

    // Steam's market anti-bot layer answers HTTP 429 when `priceoverview` is
    // requested without an `Accept-Language` header (or with the common
    // `en-US,en;q=0.9` value). A plain `en` value is accepted, so every
    // request made through this client sends it. Verified against the same
    // IP/client: en-US => 429, en => 200.
    let mut default_headers = reqwest::header::HeaderMap::new();
    default_headers.insert(
        reqwest::header::ACCEPT_LANGUAGE,
        reqwest::header::HeaderValue::from_static("en"),
    );

    let mut builder = crate::http_client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36")
        .default_headers(default_headers)
        .timeout(Duration::from_secs(8));

    match custom_proxy {
        Some(ref proxy_str) => {
            if let Ok(proxy) = reqwest::Proxy::all(proxy_str) {
                builder = builder.proxy(proxy);
            }
        }
        None => {
            builder = builder.no_proxy();
        }
    }

    builder
        .build()
        .unwrap_or_else(|_| crate::http_client::get_client().clone())
}

/// Scans the Steam Badges page of the user to find all games with active card drops remaining
pub async fn fetch_active_drops(steam_id: u64, proxy_url: Option<String>) -> Vec<ActiveDropGame> {
    if steam_id == 0 {
        return Vec::new();
    }

    let client = build_http_client(proxy_url.clone());
    let direct_client = build_http_client(None);
    let badges_url = format!(
        "https://steamcommunity.com/profiles/{}/badges/?l=english",
        steam_id
    );
    let referer = format!("https://steamcommunity.com/profiles/{}/", steam_id);

    // The "card drops remaining" counter is only rendered for the account
    // owner, so the badges page needs the same web session cookie as the
    // inventory fetch. Without it the scan silently finds 0 games.
    let cookie = resolve_inventory_cookie(steam_id, proxy_url.as_deref())
        .await
        .map(|(_, cookie)| cookie);

    let mut req1 = client.get(&badges_url).header("Referer", &referer);
    let mut req2 = direct_client.get(&badges_url).header("Referer", &referer);
    if let Some(cookie) = cookie.as_deref() {
        req1 = req1.header("Cookie", cookie);
        req2 = req2.header("Cookie", cookie);
    }

    let resp_res = if proxy_url.is_some() {
        match req1.send().await {
            Ok(r) => Ok(r),
            Err(e) => {
                logger::log_warn(&format!(
                    "Proxy failed for badges ({}), falling back to direct connection",
                    e
                ));
                req2.send().await
            }
        }
    } else {
        req2.send().await
    };

    let mut result_drops = Vec::new();

    if let Ok(resp) = resp_res {
        if resp.status().is_success() {
            if let Ok(html) = resp.text().await {
                let rows: Vec<&str> = html.split("class=\"badge_row ").collect();
                for r in rows.iter().skip(1) {
                    let app_id = if let Some(idx) = r.find("/gamecards/") {
                        let sub = &r[idx + 11..];
                        if let Some(end_idx) = sub.find('/') {
                            sub[..end_idx].parse::<u32>().unwrap_or(0)
                        } else {
                            0
                        }
                    } else {
                        0
                    };

                    if app_id == 0 {
                        continue;
                    }

                    // Extract game name. `badge_title` is also a prefix of
                    // `badge_title_row` and `badge_title_stats`, and those come
                    // first in game badge rows, so match the full class name.
                    let name = if let Some(title_idx) = r.find("class=\"badge_title\"") {
                        let sub = &r[title_idx..];
                        if let Some(start) = sub.find('>') {
                            let inner = &sub[start + 1..];
                            if let Some(end) = inner.find('<') {
                                let text = inner[..end].trim();
                                if text.is_empty() {
                                    format!("AppID {}", app_id)
                                } else {
                                    text.to_string()
                                }
                            } else {
                                format!("AppID {}", app_id)
                            }
                        } else {
                            format!("AppID {}", app_id)
                        }
                    } else {
                        format!("AppID {}", app_id)
                    };

                    // Extract remaining cards
                    let mut remaining: u32 = 0;
                    let patterns = [
                        "card drops remaining",
                        "card drop remaining",
                        "drops remaining",
                        "kart dÃ¼ÅŸÃ¼rme hakkÄ±nÄ±z kaldÄ±",
                        "kart kaldÄ±",
                    ];
                    for pat in &patterns {
                        if let Some(pos) = r.find(pat) {
                            let before = &r[..pos];
                            if let Some(span_start) = before.rfind('>') {
                                let num_str = before[span_start + 1..].trim();
                                if let Ok(n) = num_str.parse::<u32>() {
                                    remaining = n;
                                    break;
                                }
                            }
                        }
                    }

                    if remaining > 0 {
                        result_drops.push(ActiveDropGame {
                            app_id,
                            name: clean_html_entities(&name),
                            remaining_cards: remaining,
                            cards_dropped: 0,
                        });
                    }
                }
            }
        }
    }

    // Sort by remaining cards descending
    result_drops.sort_by(|a, b| b.remaining_cards.cmp(&a.remaining_cards));
    logger::log_info(&format!(
        "Active drops scan for {}: found {} games with card drops",
        steam_id,
        result_drops.len()
    ));
    set_cached_active_drops(steam_id, result_drops.clone());
    result_drops
}

fn clean_html_entities(s: &str) -> String {
    // Badge titles contain `&nbsp;` plus long tab runs between the game name
    // and the "View details" link. Collapse all whitespace so the name does
    // not render with a huge gap (and so it can match inventory game names).
    s.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

static INVENTORY_FETCH_GATE: OnceLock<tokio::sync::Mutex<Instant>> = OnceLock::new();

async fn pace_inventory_request(min_spacing: Duration) {
    let gate = INVENTORY_FETCH_GATE
        .get_or_init(|| tokio::sync::Mutex::new(Instant::now() - Duration::from_secs(10)));
    let mut last = gate.lock().await;
    let elapsed = last.elapsed();
    if elapsed < min_spacing {
        tokio::time::sleep(min_spacing - elapsed).await;
    }
    *last = Instant::now();
}

async fn resolve_inventory_cookie(
    steam_id: u64,
    proxy_url: Option<&str>,
) -> Option<(String, String)> {
    let tok_opt = crate::telegram::get_runtime_accounts()
        .into_iter()
        .find_map(|arc| {
            arc.lock().ok().and_then(|a| {
                if a.steam_id == steam_id {
                    a.refresh_token.clone().filter(|t| !t.trim().is_empty())
                } else {
                    None
                }
            })
        });
    let tok = tok_opt?;
    if let Ok((sid, sls)) = get_steam_web_session(&tok, proxy_url).await {
        Some((tok, format!("sessionid={}; steamLoginSecure={};", sid, sls)))
    } else {
        None
    }
}

/// Fetch complete inventory items for cards (753), CS2 (730), TF2 (440)
/// Enforces safe global Steam rate-limit pacing (>= 2800ms), session auth cookies, and 429/401 backoff retry.
pub async fn fetch_detailed_inventory(
    steam_id: u64,
    proxy_url: Option<String>,
) -> Vec<InventoryItem> {
    if steam_id == 0 {
        return Vec::new();
    }

    let client = build_http_client(proxy_url.clone());
    let direct_client = build_http_client(None);
    let mut items = Vec::new();
    let referer = format!("https://steamcommunity.com/profiles/{}/inventory", steam_id);

    let mut auth_pair = resolve_inventory_cookie(steam_id, proxy_url.as_deref()).await;

    // Contexts to fetch: 753/6 (Cards/Steam items), 730/2 (CS2), 440/2 (TF2)
    let endpoints = [
        (753, 6, "Steam Cards & Community"),
        (730, 2, "Counter-Strike 2"),
        (440, 2, "Team Fortress 2"),
    ];

    for (app_id, context_id, label) in endpoints {
        let mut start_asset_id: Option<String> = None;
        for _page in 0..15 {
            let url = if let Some(ref start_id) = start_asset_id {
                format!(
                    "https://steamcommunity.com/inventory/{}/{}/{}?l=english&count=500&start_assetid={}",
                    steam_id, app_id, context_id, start_id
                )
            } else {
                format!(
                    "https://steamcommunity.com/inventory/{}/{}/{}?l=english&count=500",
                    steam_id, app_id, context_id
                )
            };

            let mut has_more = false;
            for attempt in 0..3 {
                // Global rate-limit guard (>= 2800ms between all /inventory/ calls to prevent HTTP 429)
                pace_inventory_request(Duration::from_millis(2800)).await;

                let cookie_str = auth_pair.as_ref().map(|(_, c)| c.as_str()).unwrap_or("");
                let mut req1 = client
                    .get(&url)
                    .header("Referer", &referer)
                    .header("Accept", "application/json, text/javascript, */*; q=0.01");
                let mut req2 = direct_client
                    .get(&url)
                    .header("Referer", &referer)
                    .header("Accept", "application/json, text/javascript, */*; q=0.01");
                if !cookie_str.is_empty() {
                    req1 = req1.header("Cookie", cookie_str);
                    req2 = req2.header("Cookie", cookie_str);
                }

                let t0 = Instant::now();
                let resp_res = if proxy_url.is_some() {
                    match req1.send().await {
                        Ok(r) => Ok(r),
                        Err(e) => {
                            logger::log_warn(&format!(
                                "Proxy failed for {} inventory: {}, falling back to direct",
                                label, e
                            ));
                            req2.send().await
                        }
                    }
                } else {
                    req2.send().await
                };

                let latency = t0.elapsed().as_millis() as u64;
                match resp_res {
                    Ok(resp) => {
                        let code = resp.status().as_u16();
                        if resp.status().is_success() {
                            crate::debug_log::record_api_request(true, false, latency, 0);
                            if let Ok(json) = resp.json::<serde_json::Value>().await {
                                parse_inventory_json(&json, &mut items, app_id);
                                let more =
                                    json.get("more_items").and_then(|m| m.as_i64()).unwrap_or(0)
                                        == 1
                                        || json
                                            .get("more_items")
                                            .and_then(|m| m.as_bool())
                                            .unwrap_or(false);
                                if more {
                                    if let Some(last) =
                                        json.get("last_assetid").and_then(|v| v.as_str())
                                    {
                                        if !last.is_empty()
                                            && start_asset_id.as_deref() != Some(last)
                                        {
                                            start_asset_id = Some(last.to_string());
                                            has_more = true;
                                        }
                                    }
                                }
                            }
                            break;
                        } else if code == 429 && attempt < 2 {
                            let wait_secs = if attempt == 0 { 18 } else { 36 };
                            crate::debug_log::record_api_request(false, true, latency, wait_secs);
                            logger::log_warn(&format!(
                                "â³ Steam inventory 429 rate-limit for {} ({}); backing off {}s (attempt {}/3)...",
                                label, steam_id, wait_secs, attempt + 1
                            ));
                            tokio::time::sleep(Duration::from_secs(wait_secs)).await;
                        } else if code == 401 && attempt < 2 {
                            crate::debug_log::record_api_request(false, false, latency, 0);
                            if let Some((ref tok, _)) = auth_pair {
                                if let Ok((sid, sls)) =
                                    get_steam_web_session(tok, proxy_url.as_deref()).await
                                {
                                    auth_pair = Some((
                                        tok.clone(),
                                        format!("sessionid={}; steamLoginSecure={};", sid, sls),
                                    ));
                                    logger::log_warn(&format!("ğŸ”‘ Refreshed Steam web session after HTTP 401 for {} inventory; retrying...", label));
                                    tokio::time::sleep(Duration::from_secs(3)).await;
                                    continue;
                                }
                            }
                            logger::log_warn(&format!("Steam inventory API returned HTTP 401 Unauthorized for {} (check QR login/privacy)", label));
                            break;
                        } else {
                            crate::debug_log::record_api_request(false, code == 429, latency, 0);
                            logger::log_warn(&format!(
                                "Steam inventory API returned HTTP {} for {}",
                                resp.status(),
                                label
                            ));
                            break;
                        }
                    }
                    Err(e) => {
                        crate::debug_log::record_api_request(false, false, latency, 0);
                        logger::log_warn(&format!(
                            "Network error fetching {} inventory: {}",
                            label, e
                        ));
                        break;
                    }
                }
            }

            if !has_more {
                break;
            }
        }
    }

    logger::log_success(&format!(
        "Successfully loaded {} inventory items for SteamID {}",
        items.len(),
        steam_id
    ));
    set_cached_detailed_inventory(steam_id, items.clone());

    // Spawn background task to fetch live Steam Community Market prices for all unique items
    let needed: Vec<(u32, String)> = items
        .iter()
        .filter(|i| i.marketable && !i.market_hash_name.is_empty())
        .map(|i| (i.app_id, i.market_hash_name.clone()))
        .collect::<std::collections::HashSet<_>>()
        .into_iter()
        .collect();

    if !needed.is_empty() {
        let sid = steam_id;
        let p_url = proxy_url.clone();
        // Reuse the Steam web session resolved for the inventory request so
        // price requests are authenticated (much higher market rate limit).
        let price_cookie = auth_pair.as_ref().map(|(_, c)| c.clone());
        // Publish progress synchronously so the UI can immediately wait for
        // this batch (the spawned task may start a moment later).
        set_price_refresh_progress(Some((0, needed.len())));
        tokio::spawn(async move {
            update_inventory_market_prices(sid, needed, p_url, price_cookie, None).await;
        });
    }

    items
}

fn parse_inventory_json(
    json: &serde_json::Value,
    items: &mut Vec<InventoryItem>,
    default_app_id: u32,
) {
    let assets = match json.get("assets").and_then(|a| a.as_array()) {
        Some(a) => a,
        None => return,
    };
    let descriptions = match json.get("descriptions").and_then(|d| d.as_array()) {
        Some(d) => d,
        None => return,
    };

    for asset in assets {
        let classid = asset.get("classid").and_then(|c| c.as_str()).unwrap_or("");
        let assetid = asset.get("assetid").and_then(|a| a.as_str()).unwrap_or("");
        let instanceid = asset
            .get("instanceid")
            .and_then(|i| i.as_str())
            .unwrap_or("0");
        let amount = asset
            .get("amount")
            .and_then(|a| a.as_str())
            .and_then(|a| a.parse::<u32>().ok())
            .unwrap_or(1);

        let desc_opt = descriptions
            .iter()
            .find(|d| {
                d.get("classid").and_then(|c| c.as_str()) == Some(classid)
                    && d.get("instanceid").and_then(|i| i.as_str()).unwrap_or("0") == instanceid
            })
            .or_else(|| {
                descriptions
                    .iter()
                    .find(|d| d.get("classid").and_then(|c| c.as_str()) == Some(classid))
            });

        if let Some(desc) = desc_opt {
            let name = desc
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or("Unknown")
                .to_string();
            let market_hash_name = desc
                .get("market_hash_name")
                .and_then(|n| n.as_str())
                .unwrap_or(&name)
                .to_string();
            let icon_url_suffix = desc.get("icon_url").and_then(|u| u.as_str()).unwrap_or("");
            let icon_url = if icon_url_suffix.is_empty() {
                String::new()
            } else {
                format!(
                    "https://community.akamai.steamstatic.com/economy/image/{}",
                    icon_url_suffix
                )
            };

            let marketable = desc.get("marketable").and_then(|m| m.as_i64()).unwrap_or(0) == 1;
            let tradable = desc.get("tradable").and_then(|t| t.as_i64()).unwrap_or(0) == 1;

            // Extract tags for game name and item type
            let mut game_name = String::new();
            let mut item_type = "Item".to_string();

            if let Some(tags) = desc.get("tags").and_then(|t| t.as_array()) {
                for tag in tags {
                    let cat = tag.get("category").and_then(|c| c.as_str()).unwrap_or("");
                    let loc_name = tag
                        .get("localized_tag_name")
                        .and_then(|l| l.as_str())
                        .unwrap_or("");
                    if cat == "Game" || cat == "game" {
                        game_name = loc_name.to_string();
                    } else if cat == "item_class" || cat == "Type" || cat == "cardborder" {
                        item_type = loc_name.to_string();
                    } else if cat == "Rarity" || cat == "rarity" {
                        // Rarity is not part of InventoryItem yet.
                    }
                }
            }

            if game_name.is_empty() {
                game_name = match default_app_id {
                    730 => "Counter-Strike 2".to_string(),
                    440 => "Team Fortress 2".to_string(),
                    _ => "Steam".to_string(),
                };
            }

            // Only use cached real Steam Market price - no estimated/fake prices
            let (base_price_opt, seller_receives_opt) =
                if let Some((p, r)) = get_cached_item_price(default_app_id, &market_hash_name) {
                    if crate::data::get_global_settings().price_history_enabled {
                        record_price(&market_hash_name, p);
                    }
                    (Some(p), Some(r))
                } else {
                    (None, None)
                };

            items.push(InventoryItem {
                asset_id: assetid.to_string(),
                class_id: classid.to_string(),
                instance_id: instanceid.to_string(),
                name,
                market_hash_name,
                icon_url,
                item_type,
                game_name,
                app_id: default_app_id,
                amount,
                marketable,
                tradable,
                market_price: base_price_opt,
                user_receives: seller_receives_opt,
            });
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedMarketPrice {
    price: f64,
    receives: f64,
    fetched_ts: u64,
}

static LIVE_PRICE_CACHE: OnceLock<Mutex<HashMap<(u32, String), CachedMarketPrice>>> =
    OnceLock::new();
static PRICE_FETCH_GATE: OnceLock<tokio::sync::Mutex<Instant>> = OnceLock::new();
static PRICE_FETCH_PROGRESS: OnceLock<Mutex<Option<(usize, usize)>>> = OnceLock::new();
/// Progress of the "My Listings" price loading loop (done, total).
static LISTING_PRICE_PROGRESS: OnceLock<Mutex<Option<(usize, usize)>>> = OnceLock::new();

/// Fiyat geÃ§miÅŸi Ã¶nbelleÄŸi: market_hash_name -> PriceHistory
static PRICE_HISTORY_CACHE: OnceLock<Mutex<HashMap<String, PriceHistory>>> = OnceLock::new();

fn price_cache_path() -> std::path::PathBuf {
    let base = crate::paths::ensure_data_dir();
    base.join("market_prices_cache.json")
}

fn current_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn load_price_cache_from_disk() -> HashMap<(u32, String), CachedMarketPrice> {
    let mut map = HashMap::new();
    let Ok(raw) = std::fs::read_to_string(price_cache_path()) else {
        return map;
    };
    let Ok(disk) = serde_json::from_str::<HashMap<String, CachedMarketPrice>>(&raw) else {
        return map;
    };
    let now = current_unix_secs();
    const TTL_SECS: u64 = 24 * 3600; // 24 hours fresh TTL
    for (k, v) in disk {
        if v.price > 0.0 && now.saturating_sub(v.fetched_ts) <= TTL_SECS {
            if let Some((app_s, hash_name)) = k.split_once('|') {
                if let Ok(app_id) = app_s.parse::<u32>() {
                    map.insert((app_id, hash_name.to_string()), v);
                }
            }
        }
    }
    map
}

fn save_price_cache_to_disk(map: &HashMap<(u32, String), CachedMarketPrice>) {
    let mut disk = HashMap::with_capacity(map.len());
    for ((app_id, hash_name), v) in map {
        disk.insert(format!("{}|{}", app_id, hash_name), v.clone());
    }
    if let Ok(json) = serde_json::to_string(&disk) {
        let _ = std::fs::write(price_cache_path(), json);
    }
}

fn inventory_cache_path() -> std::path::PathBuf {
    let base = crate::paths::ensure_data_dir();
    base.join("inventory_cache.json")
}

fn inventory_counts_path() -> std::path::PathBuf {
    let base = crate::paths::ensure_data_dir();
    base.join("inventory_counts.json")
}

fn load_inventory_counts_from_disk() -> HashMap<u64, AccountInventoryInfo> {
    let Ok(raw) = std::fs::read_to_string(inventory_counts_path()) else {
        return HashMap::new();
    };
    serde_json::from_str::<HashMap<u64, AccountInventoryInfo>>(&raw).unwrap_or_default()
}

fn save_inventory_counts_to_disk(map: &HashMap<u64, AccountInventoryInfo>) {
    if let Ok(json) = serde_json::to_string(map) {
        let _ = std::fs::write(inventory_counts_path(), json);
    }
}

fn load_inventory_cache_from_disk() -> HashMap<u64, CachedInventory> {
    let map = HashMap::new();
    let Ok(raw) = std::fs::read_to_string(inventory_cache_path()) else {
        return map;
    };
    match serde_json::from_str::<HashMap<u64, CachedInventory>>(&raw) {
        Ok(disk) => disk,
        Err(_) => map,
    }
}

fn save_inventory_cache_to_disk(map: &HashMap<u64, CachedInventory>) {
    if let Ok(json) = serde_json::to_string(map) {
        let _ = std::fs::write(inventory_cache_path(), json);
    }
}

fn get_live_price_cache() -> &'static Mutex<HashMap<(u32, String), CachedMarketPrice>> {
    LIVE_PRICE_CACHE.get_or_init(|| Mutex::new(load_price_cache_from_disk()))
}

pub fn get_price_refresh_progress() -> Option<(usize, usize)> {
    PRICE_FETCH_PROGRESS
        .get_or_init(|| Mutex::new(None))
        .lock()
        .ok()
        .and_then(|g| *g)
}

fn set_price_refresh_progress(prog: Option<(usize, usize)>) {
    if let Ok(mut g) = PRICE_FETCH_PROGRESS.get_or_init(|| Mutex::new(None)).lock() {
        *g = prog;
    }
}

/// Progress of the "My Listings" price loading loop, shown in the UI while
/// listings are refreshed. `None` when idle.
pub fn get_listing_price_progress() -> Option<(usize, usize)> {
    LISTING_PRICE_PROGRESS
        .get_or_init(|| Mutex::new(None))
        .lock()
        .ok()
        .and_then(|g| *g)
}

fn set_listing_price_progress(prog: Option<(usize, usize)>) {
    if let Ok(mut g) = LISTING_PRICE_PROGRESS
        .get_or_init(|| Mutex::new(None))
        .lock()
    {
        *g = prog;
    }
}

/// Minutes left on the shared Steam Market 429 cooldown, if one is active.
pub fn market_rate_limit_minutes_remaining() -> Option<u64> {
    price_rate_limit_remaining().map(|d| (d.as_secs() + 59) / 60)
}

fn get_price_history_cache() -> &'static Mutex<HashMap<String, PriceHistory>> {
    PRICE_HISTORY_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// KaydedilmiÅŸ fiyat geÃ§miÅŸini dÃ¶ndÃ¼rÃ¼r
pub fn get_price_history(market_hash_name: &str) -> Option<PriceHistory> {
    if let Ok(c) = get_price_history_cache().lock() {
        c.get(market_hash_name).cloned()
    } else {
        None
    }
}

/// Returns (price_points, pct_change_from_first) for Inventory sparkline & % delta badge.
pub fn get_price_history_stats(market_hash_name: &str) -> Option<(Vec<f64>, Option<f64>)> {
    let hist = get_price_history(market_hash_name)?;
    if hist.entries.is_empty() {
        return None;
    }
    let pts: Vec<f64> = hist.entries.iter().map(|e| e.price).collect();
    let pct = if pts.len() >= 2 && pts[0] > 0.0 {
        let first = pts[0];
        let last = *pts.last().unwrap_or(&first);
        Some(((last - first) / first) * 100.0)
    } else {
        None
    };
    Some((pts, pct))
}

/// Yeni fiyatÄ± kaydeder (deÄŸiÅŸtiyse)
pub fn record_price(market_hash_name: &str, price: f64) {
    let timestamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    if let Ok(mut c) = get_price_history_cache().lock() {
        let entry = c
            .entry(market_hash_name.to_string())
            .or_insert_with(PriceHistory::new);
        // Son fiyattan farklÄ±ysa kaydet
        if let Some(last) = entry.entries.last() {
            if (last.price - price).abs() < 0.001 {
                return;
            }
        }
        entry.add(timestamp, price);
    }
}

pub fn get_cached_item_price(app_id: u32, market_hash_name: &str) -> Option<(f64, f64)> {
    let now = current_unix_secs();
    if let Ok(c) = get_live_price_cache().lock() {
        if let Some(entry) = c.get(&(app_id, market_hash_name.to_string())) {
            // Keep the in-memory freshness window in sync with the on-disk
            // cache (24h) so a refresh does not re-fetch everything and
            // trigger Steam's rate limit again.
            if now.saturating_sub(entry.fetched_ts) <= 24 * 3600 {
                return Some((entry.price, entry.receives));
            }
        }
    }
    None
}

pub fn set_cached_item_price(app_id: u32, market_hash_name: &str, price: (f64, f64)) {
    if let Ok(mut c) = get_live_price_cache().lock() {
        c.insert(
            (app_id, market_hash_name.to_string()),
            CachedMarketPrice {
                price: price.0,
                receives: price.1,
                fetched_ts: current_unix_secs(),
            },
        );
    }
}

pub fn invalidate_market_prices_for(keys: &[(u32, String)]) {
    if let Ok(mut c) = get_live_price_cache().lock() {
        for k in keys {
            c.remove(k);
        }
        save_price_cache_to_disk(&c);
    }
}

pub fn parse_usd_price(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "--" {
        return None;
    }
    let filtered: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
        .collect();
    if filtered.is_empty() {
        return None;
    }
    // Handle US "$1,234.56" vs European "0,14" cleanly
    let normalized = if filtered.contains('.') && filtered.contains(',') {
        filtered.replace(',', "")
    } else if filtered.contains(',') {
        let parts: Vec<&str> = filtered.split(',').collect();
        if parts.len() == 2 && parts[1].len() <= 2 {
            filtered.replace(',', ".")
        } else {
            filtered.replace(',', "")
        }
    } else {
        filtered
    };
    normalized
        .parse::<f64>()
        .ok()
        .filter(|&p| p.is_finite() && p >= 0.01)
}

/// Serializes all Steam Market price requests and enforces a minimum spacing
/// between them. Prevents the HTTP 429 storm caused by firing 10 requests at
/// once: Steam rate-limits `priceoverview` per IP and keeps extending the
/// block while retries keep hammering it.
async fn pace_market_request(min_spacing: Duration) {
    let gate = PRICE_FETCH_GATE.get_or_init(|| tokio::sync::Mutex::new(Instant::now()));
    let mut next_allowed = gate.lock().await;
    let now = Instant::now();
    if *next_allowed > now {
        tokio::time::sleep(*next_allowed - now).await;
    }
    *next_allowed = Instant::now() + min_spacing;
}

/// Pauses all market price requests for `cooldown` after Steam answers 429.
/// A single global pause is much more effective than each item retrying with
/// its own backoff (which is what kept the IP blocked for minutes before).
async fn pace_market_cooldown(cooldown: Duration) {
    let gate = PRICE_FETCH_GATE.get_or_init(|| tokio::sync::Mutex::new(Instant::now()));
    let mut next_allowed = gate.lock().await;
    let until = Instant::now() + cooldown;
    if until > *next_allowed {
        *next_allowed = until;
    }
}

/// Steam has temporarily blocked market price requests for this IP. While
/// this is set, no new price requests are sent at all: retrying during the
/// block is exactly what kept extending it in earlier versions.
static PRICE_RATE_LIMIT_UNTIL: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();

fn price_rate_limit_remaining() -> Option<Duration> {
    let lock = PRICE_RATE_LIMIT_UNTIL.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        if let Some(until) = *guard {
            let now = Instant::now();
            if until > now {
                return Some(until - now);
            }
            *guard = None;
        }
    }
    None
}

fn mark_price_rate_limited(cooldown: Duration) {
    let lock = PRICE_RATE_LIMIT_UNTIL.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        let until = Instant::now() + cooldown;
        if (*guard).map_or(true, |current| until > current) {
            *guard = Some(until);
        }
    }
}

async fn fetch_priceoverview_once(
    client: &reqwest::Client,
    app_id: u32,
    market_hash_name: &str,
    cookie: Option<&str>,
) -> Result<Option<f64>, u16> {
    let url = format!(
        "https://steamcommunity.com/market/priceoverview/?country=US&currency=1&appid={}&market_hash_name={}",
        app_id,
        crate::data::urlencoding_encode(market_hash_name)
    );
    let t0 = Instant::now();
    let mut request = client
        .get(&url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .header("Accept", "application/json, text/javascript, */*; q=0.01")
        .header("Accept-Language", "en")
        .header("X-Requested-With", "XMLHttpRequest")
        .header("Referer", "https://steamcommunity.com/market/");
    // A logged-in Steam session gets a much higher market rate limit than an
    // anonymous client. The account's steamLoginSecure cookies are already
    // resolved for the inventory fetch, so reuse them here.
    if let Some(c) = cookie {
        request = request.header("Cookie", c);
    }
    let resp = request.send().await.map_err(|_| {
        crate::debug_log::record_api_request(false, false, t0.elapsed().as_millis() as u64, 0);
        0u16
    })?;

    let code = resp.status().as_u16();
    let ms = t0.elapsed().as_millis() as u64;
    if !resp.status().is_success() {
        crate::debug_log::record_api_request(
            false,
            code == 429,
            ms,
            if code == 429 { 15 } else { 0 },
        );
        return Err(code);
    }
    crate::debug_log::record_api_request(true, false, ms, 0);
    let json: serde_json::Value = resp.json().await.map_err(|_| 0u16)?;
    if !json
        .get("success")
        .and_then(|s| s.as_bool())
        .unwrap_or(false)
    {
        return Ok(None);
    }
    let lowest = json
        .get("lowest_price")
        .and_then(|p| p.as_str())
        .and_then(parse_usd_price);
    let median = json
        .get("median_price")
        .and_then(|p| p.as_str())
        .and_then(parse_usd_price);
    // Protect against extreme outlier ask listings while preferring live lowest ask when reasonable
    let price_opt = match (lowest, median) {
        (Some(l), Some(m)) if l > m * 2.5 => Some(m),
        (Some(l), _) => Some(l),
        (None, Some(m)) => Some(m),
        (None, None) => None,
    };
    Ok(price_opt)
}

async fn fetch_histogram_prices(
    client: &reqwest::Client,
    app_id: u32,
    market_hash_name: &str,
    cookie: Option<&str>,
) -> Option<(Option<f64>, Option<f64>)> {
    let listing_url = format!(
        "https://steamcommunity.com/market/listings/{}/{}",
        app_id,
        crate::data::urlencoding_encode(market_hash_name)
    );
    let mut listing_request = client
        .get(&listing_url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
        )
        .header("Accept-Language", "en");
    if let Some(c) = cookie {
        listing_request = listing_request.header("Cookie", c);
    }
    let html = listing_request.send().await.ok()?.text().await.ok()?;
    let marker = "Market_LoadOrderSpread(";
    let idx = html.find(marker)?;
    let rest = &html[idx + marker.len()..];
    let end = rest.find(')')?;
    let nameid: u64 = rest[..end].trim().parse().ok()?;

    let hist_url = format!(
        "https://steamcommunity.com/market/itemordershistogram?country=US&language=english&currency=1&item_nameid={}",
        nameid
    );
    let mut hist_request = client
        .get(&hist_url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
        )
        .header("Accept-Language", "en")
        .header("Referer", &listing_url);
    if let Some(c) = cookie {
        hist_request = hist_request.header("Cookie", c);
    }
    let hist: serde_json::Value = hist_request.send().await.ok()?.json().await.ok()?;
    let sell_cents = hist.get("lowest_sell_order").and_then(|v| {
        v.as_str()
            .and_then(|s| s.parse::<f64>().ok())
            .or_else(|| v.as_f64())
    });
    let buy_cents = hist.get("highest_buy_order").and_then(|v| {
        v.as_str()
            .and_then(|s| s.parse::<f64>().ok())
            .or_else(|| v.as_f64())
    });
    let sell_usd = sell_cents
        .map(|c| c / 100.0)
        .filter(|&u| u.is_finite() && u >= 0.01);
    let buy_usd = buy_cents
        .map(|c| c / 100.0)
        .filter(|&u| u.is_finite() && u >= 0.01);
    Some((sell_usd, buy_usd))
}

async fn fetch_histogram_fallback(
    client: &reqwest::Client,
    app_id: u32,
    market_hash_name: &str,
    cookie: Option<&str>,
) -> Option<f64> {
    let (sell_usd, buy_usd) =
        fetch_histogram_prices(client, app_id, market_hash_name, cookie).await?;
    sell_usd.or(buy_usd)
}

/// Fetches the current highest buyer order price (`highest_buy_order`) for instant market selling.
pub async fn fetch_item_buy_order_price(
    market_hash_name: &str,
    app_id: u32,
    proxy_url: Option<String>,
) -> Option<f64> {
    let client = build_http_client(proxy_url);
    let (sell_usd, buy_usd) =
        fetch_histogram_prices(&client, app_id, market_hash_name, None).await?;
    buy_usd.or(sell_usd)
}

/// Refreshes live USD -> TRY / EUR / RUB / GBP currency rates once in the background.
pub async fn refresh_exchange_rates_async() {
    let client = build_http_client(None);
    if let Ok(resp) = client
        .get("https://open.er-api.com/v6/latest/USD")
        .send()
        .await
    {
        if let Ok(json) = resp.json::<serde_json::Value>().await {
            if let Some(rates) = json.get("rates") {
                let try_r = rates.get("TRY").and_then(|v| v.as_f64()).unwrap_or(35.0);
                let eur_r = rates.get("EUR").and_then(|v| v.as_f64()).unwrap_or(0.93);
                let rub_r = rates.get("RUB").and_then(|v| v.as_f64()).unwrap_or(98.0);
                let gbp_r = rates.get("GBP").and_then(|v| v.as_f64()).unwrap_or(0.79);
                crate::data::update_exchange_rates(try_r, eur_r, rub_r, gbp_r);
            }
        }
    }
}

/// Fetch real-time market price for a single item by market_hash_name.
/// Requests are paced globally (see `pace_market_request`) and a 429 puts all
/// price requests on a shared cooldown instead of retrying every item at once.
pub async fn fetch_market_price(
    market_hash_name: &str,
    app_id: u32,
    proxy_url: Option<String>,
) -> Option<(f64, f64)> {
    let client = build_http_client(proxy_url);
    fetch_market_price_with_client(&client, market_hash_name, app_id, None).await
}

/// Same as [`fetch_market_price`] but reuses an existing HTTP client so a whole
/// inventory batch shares one keep-alive connection instead of opening a new
/// TLS connection for every single item. `cookie` is the account's Steam web
/// session (`steamLoginSecure`); sending it makes Steam treat the requests as
/// logged-in market traffic instead of anonymous scraping.
async fn fetch_market_price_with_client(
    client: &reqwest::Client,
    market_hash_name: &str,
    app_id: u32,
    cookie: Option<&str>,
) -> Option<(f64, f64)> {
    if market_hash_name.trim().is_empty() {
        return None;
    }

    // Reuse a fresh cached price (same 24h TTL as the on-disk cache)
    if let Some(cached) = get_cached_item_price(app_id, market_hash_name) {
        return Some(cached);
    }

    // While Steam's 429 block is active, do not send any request at all.
    // Callers like the listings loop therefore cannot extend the block.
    if price_rate_limit_remaining().is_some() {
        return None;
    }

    // Only two attempts, and only for transient network/HTTP errors. A 429
    // never retries: it aborts all price requests for 10 minutes. Hammering
    // the endpoint during a block is what previously kept the IP blocked.
    for attempt in 0..2u32 {
        pace_market_request(Duration::from_millis(3500)).await;

        match fetch_priceoverview_once(client, app_id, market_hash_name, cookie).await {
            Ok(Some(price)) => {
                let receives = calculate_seller_receives(price);
                set_cached_item_price(app_id, market_hash_name, (price, receives));
                record_price(market_hash_name, price);
                return Some((price, receives));
            }
            Ok(None) => {
                // Steam responded but the item cannot be priced; histogram fallback below.
                break;
            }
            Err(429) => {
                mark_price_rate_limited(Duration::from_secs(600));
                logger::log_warn(&format!(
                    "â³ Steam Market 429 for {} â€” stopping price requests for 10 minutes so the limit can expire.",
                    market_hash_name
                ));
                return None;
            }
            Err(code) => {
                logger::log_warn(&format!(
                    "âš  Steam Market price request failed for {} (HTTP {})",
                    market_hash_name, code
                ));
                if attempt == 0 {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                } else {
                    return None;
                }
            }
        }
    }

    // Histogram fallback only when Steam answered successfully but returned no
    // price (never during a 429 block).
    pace_market_request(Duration::from_millis(3500)).await;
    if let Some(price) = fetch_histogram_fallback(client, app_id, market_hash_name, cookie).await {
        let receives = calculate_seller_receives(price);
        set_cached_item_price(app_id, market_hash_name, (price, receives));
        record_price(market_hash_name, price);
        return Some((price, receives));
    }

    None
}

/// Inventory price updater.
///
/// Runs requests strictly one-by-one through the shared market gate. The old
/// implementation fired 10 concurrent requests which immediately triggered
/// Steam 429 for every single item, so users never saw prices after refresh.
/// Progress is published so the UI can show "prices 3/21" and prices are
/// persisted to disk as soon as they arrive.
pub async fn update_inventory_market_prices(
    steam_id: u64,
    needed: Vec<(u32, String)>,
    proxy_url: Option<String>,
    cookie: Option<String>,
    ui_ctx: Option<UiContext>,
) {
    let total = needed.len();
    if total == 0 {
        return;
    }

    // If Steam blocked us recently, do not send a single request. This is the
    // key to letting the block expire instead of extending it.
    if let Some(remaining) = price_rate_limit_remaining() {
        set_price_refresh_progress(None);
        logger::log_warn(&format!(
            "â³ Steam price limit is still active for ~{}s â€” skipping this price batch without sending requests. Try again after it expires.",
            remaining.as_secs()
        ));
        if let Some(ref ctx) = ui_ctx {
            ctx.request_repaint();
        }
        return;
    }

    logger::log_info(&format!(
        "ğŸ”„ Starting paced price fetch for {} unique items (SteamID {}, session auth: {})",
        total,
        steam_id,
        if cookie.is_some() { "yes" } else { "no" }
    ));

    set_price_refresh_progress(Some((0, total)));
    if let Some(ref ctx) = ui_ctx {
        ctx.request_repaint();
    }

    // Give the shared Steam IP rate window a short break after the inventory
    // requests before starting market price requests.
    pace_market_cooldown(Duration::from_secs(5)).await;

    let mut updated_count = 0usize;
    let mut aborted_by_limit = false;

    // One client for the whole batch: keeps the TLS/HTTP connection alive and
    // avoids 21 separate handshakes (which also look suspicious to Steam).
    let client = build_http_client(proxy_url.clone());

    for (idx, (app_id, market_hash_name)) in needed.into_iter().enumerate() {
        let result =
            fetch_market_price_with_client(&client, &market_hash_name, app_id, cookie.as_deref())
                .await;

        if let Some((price, receives)) = result {
            if let Ok(mut cache) = get_detailed_cache().lock() {
                if let Some(inv) = cache.get_mut(&steam_id) {
                    for it in inv.items.iter_mut() {
                        if it.app_id == app_id && it.market_hash_name == market_hash_name {
                            it.market_price = Some(price);
                            it.user_receives = Some(receives);
                        }
                    }
                }
            }
            updated_count += 1;
        } else if price_rate_limit_remaining().is_some() {
            // fetch_market_price_with_client just received a 429.
            aborted_by_limit = true;
            set_price_refresh_progress(Some((idx + 1, total)));
            if let Some(ref ctx) = ui_ctx {
                ctx.request_repaint();
            }
            break;
        }

        set_price_refresh_progress(Some((idx + 1, total)));
        if let Some(ref ctx) = ui_ctx {
            ctx.request_repaint();
        }
    }

    set_price_refresh_progress(None);

    // Persist both caches so prices survive an app restart and do not need to
    // be fetched again on the next launch.
    if let Ok(c) = get_live_price_cache().lock() {
        save_price_cache_to_disk(&c);
    }
    if let Ok(cache) = get_detailed_cache().lock() {
        save_inventory_cache_to_disk(&*cache);
    }

    if let Some(ref ctx) = ui_ctx {
        ctx.request_repaint();
    }

    if aborted_by_limit {
        let mins = price_rate_limit_remaining()
            .map(|d| (d.as_secs() + 59) / 60)
            .unwrap_or(10);
        logger::log_warn(&format!(
            "â›” Steam 429 rate-limit: stopped after {}/{} prices. Price requests are paused for ~{} min â€” refresh again after the limit expires.",
            updated_count, total, mins
        ));
    } else if updated_count > 0 {
        logger::log_success(&format!(
            "ğŸ’² Loaded real Steam Market prices for {}/{} unique item(s) (SteamID {})",
            updated_count, total, steam_id
        ));
    } else {
        logger::log_warn(&format!(
            "âš  Could not fetch Steam Market prices for SteamID {} (Steam rate-limit or unmarketable items).",
            steam_id
        ));
    }
}

/// Clears cached prices for the given account's marketable items (when `force_refresh`) and fetches fresh Steam prices.
pub async fn refresh_inventory_prices_for_account(
    steam_id: u64,
    proxy_url: Option<String>,
    force_refresh: bool,
    ui_ctx: Option<UiContext>,
) {
    let items = get_cached_detailed_inventory(steam_id);
    let needed: Vec<(u32, String)> = items
        .iter()
        .filter(|i| i.marketable && !i.market_hash_name.is_empty())
        .map(|i| (i.app_id, i.market_hash_name.clone()))
        .collect::<std::collections::HashSet<_>>()
        .into_iter()
        .collect();

    if needed.is_empty() {
        return;
    }
    if force_refresh {
        invalidate_market_prices_for(&needed);
        // Don't clear estimated prices from detailed cache - keep them as fallback.
        // Real Steam prices will replace them when successfully fetched.
        if let Some(ref ctx) = ui_ctx {
            ctx.request_repaint();
        }
    }
    update_inventory_market_prices(steam_id, needed, proxy_url, None, ui_ctx).await;
}

/// Bulk sell result
#[derive(Debug, Clone)]
pub struct BulkSellResult {
    pub total_sold: usize,
    pub total_gross: f64,
    pub total_net: f64,
    pub requires_mobile_confirmation: bool,
    pub mobile_confirmation_count: usize,
    pub error_count: usize,
    pub error_message: Option<String>,
    pub sold_asset_ids: Vec<String>,
}

/// Obtain Steam web session cookies (`sessionid` and `steamLoginSecure`) from a refresh token
pub async fn get_steam_web_session(
    refresh_token: &str,
    proxy_url: Option<&str>,
) -> Result<(String, String), String> {
    let client = if let Some(proxy_str) = proxy_url.filter(|p| !p.trim().is_empty()) {
        if let Ok(proxy) = reqwest::Proxy::all(proxy_str) {
            crate::http_client::builder()
                .proxy(proxy)
                .timeout(Duration::from_secs(12))
                .build()
                .unwrap_or_else(|_| crate::http_client::get_client().clone())
        } else {
            crate::http_client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(12))
                .build()
                .unwrap_or_else(|_| crate::http_client::get_client().clone())
        }
    } else {
        // Bypass system/env proxies when no account proxy is configured.
        crate::http_client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(12))
            .build()
            .unwrap_or_else(|_| crate::http_client::get_client().clone())
    };

    let session_id = format!(
        "{:016x}{:08x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        std::process::id()
    );

    let finalize_url = "https://login.steampowered.com/jwt/finalizelogin";
    let body_str = format!(
        "nonce={}&sessionid={}&redir={}",
        crate::data::urlencoding_encode(refresh_token),
        crate::data::urlencoding_encode(&session_id),
        crate::data::urlencoding_encode("https://steamcommunity.com/login/home/?goto=")
    );

    let resp = client
        .post(finalize_url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
        )
        .header(
            "Content-Type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .body(body_str)
        .send()
        .await
        .map_err(|e| format!("Failed to connect to Steam login: {}", e))?;

    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid JSON from Steam login: {}", e))?;

    let steam_id = json
        .get("steamID")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Steam login returned no steamID".to_string())?;

    let transfers = json
        .get("transfer_info")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Steam login returned no transfer_info".to_string())?;

    let mut community_transfer = None;
    for t in transfers {
        if let Some(url) = t.get("url").and_then(|u| u.as_str()) {
            if url.contains("steamcommunity.com") {
                community_transfer = Some(t);
                break;
            }
        }
    }

    let transfer =
        community_transfer.ok_or_else(|| "No steamcommunity transfer URL found".to_string())?;
    let set_url = transfer.get("url").and_then(|u| u.as_str()).unwrap_or("");
    let params_obj = transfer
        .get("params")
        .and_then(|p| p.as_object())
        .ok_or_else(|| "Missing transfer params".to_string())?;

    let mut set_pairs = Vec::new();
    set_pairs.push(format!(
        "steamID={}",
        crate::data::urlencoding_encode(steam_id)
    ));
    for (k, v) in params_obj {
        if let Some(s) = v.as_str() {
            set_pairs.push(format!(
                "{}={}",
                crate::data::urlencoding_encode(k),
                crate::data::urlencoding_encode(s)
            ));
        }
    }
    let set_body = set_pairs.join("&");

    let set_resp = client
        .post(set_url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
        )
        .header(
            "Content-Type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .body(set_body)
        .send()
        .await
        .map_err(|e| format!("Failed to set token for steamcommunity: {}", e))?;

    let mut steam_login_secure = None;
    let mut final_session_id = session_id;
    for cookie_header in set_resp.headers().get_all(reqwest::header::SET_COOKIE) {
        if let Ok(cookie_str) = cookie_header.to_str() {
            if let Some(val) = cookie_str.split(';').next() {
                if let Some(token_val) = val.strip_prefix("steamLoginSecure=") {
                    steam_login_secure = Some(token_val.to_string());
                } else if let Some(sid_val) = val.strip_prefix("sessionid=") {
                    if !sid_val.trim().is_empty() {
                        final_session_id = sid_val.trim().to_string();
                    }
                }
            }
        }
    }

    let login_secure = steam_login_secure
        .ok_or_else(|| "steamLoginSecure cookie not received from Steam".to_string())?;
    Ok((final_session_id, login_secure))
}

/// Execute bulk sell operation with strategy and real Steam Market listing
pub async fn execute_bulk_sell(
    items: &[InventoryItem],
    strategy: SellStrategy,
    custom_offset: f64,
    refresh_token: Option<String>,
    steam_id: u64,
    proxy_url: Option<String>,
    identity_secret: Option<String>,
) -> BulkSellResult {
    let mut total_sold = 0;
    let mut total_gross = 0.0;
    let mut total_net = 0.0;
    let mut mobile_confirmation_count = 0;
    let mut error_count = 0;
    let mut last_error = None;
    let mut sold_asset_ids = Vec::new();

    let token = match refresh_token.filter(|t| !t.trim().is_empty()) {
        Some(t) => t,
        None => {
            return BulkSellResult {
                total_sold: 0,
                total_gross: 0.0,
                total_net: 0.0,
                requires_mobile_confirmation: false,
                mobile_confirmation_count: 0,
                error_count: items.len(),
                error_message: Some("No Steam session token. Please log in with QR code in Accounts tab to enable Market selling.".to_string()),
                sold_asset_ids: Vec::new(),
            };
        }
    };

    // Obtain real session cookies
    let (session_id, steam_login_secure) =
        match get_steam_web_session(&token, proxy_url.as_deref()).await {
            Ok(s) => s,
            Err(e) => {
                logger::log_error(&format!("Steam Market Web Auth failed: {}", e));
                return BulkSellResult {
                    total_sold: 0,
                    total_gross: 0.0,
                    total_net: 0.0,
                    requires_mobile_confirmation: false,
                    mobile_confirmation_count: 0,
                    error_count: items.len(),
                    error_message: Some(format!(
                        "Steam Web Login failed: {}. Please re-authenticate via QR code.",
                        e
                    )),
                    sold_asset_ids: Vec::new(),
                };
            }
        };

    let client = crate::http_client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap_or_else(|_| crate::http_client::get_client().clone());

    for item in items {
        if !item.marketable {
            continue;
        }

        let base_price = if strategy == SellStrategy::HighestBuyOrder {
            if let Some(bo) =
                fetch_item_buy_order_price(&item.market_hash_name, item.app_id, proxy_url.clone())
                    .await
            {
                bo
            } else {
                match item.market_price.filter(|&p| p >= 0.01) {
                    Some(p) => p,
                    None => match fetch_market_price(
                        &item.market_hash_name,
                        item.app_id,
                        proxy_url.clone(),
                    )
                    .await
                    {
                        Some((p, _)) => p,
                        None => {
                            error_count += 1;
                            last_error = Some(format!(
                                "Skipped {} (real Steam Market price unavailable)",
                                item.name
                            ));
                            continue;
                        }
                    },
                }
            }
        } else {
            match item.market_price.filter(|&p| p >= 0.01) {
                Some(p) => p,
                None => {
                    match fetch_market_price(&item.market_hash_name, item.app_id, proxy_url.clone())
                        .await
                    {
                        Some((p, _)) => p,
                        None => {
                            error_count += 1;
                            last_error = Some(format!(
                                "Skipped {} (real Steam Market price unavailable)",
                                item.name
                            ));
                            continue;
                        }
                    }
                }
            }
        };
        let gross = if strategy == SellStrategy::HighestBuyOrder {
            base_price.max(0.03)
        } else {
            strategy.compute_price(base_price, custom_offset)
        };
        let net = calculate_seller_receives(gross);
        let seller_cents = ((net * 100.0).round().max(1.0)) as u64;

        let context_id = if item.app_id == 753 { "6" } else { "2" };
        let app_id_str = item.app_id.to_string();
        let seller_cents_str = seller_cents.to_string();

        let form_body = format!(
            "sessionid={}&appid={}&contextid={}&assetid={}&amount=1&price={}",
            crate::data::urlencoding_encode(&session_id),
            crate::data::urlencoding_encode(&app_id_str),
            crate::data::urlencoding_encode(context_id),
            crate::data::urlencoding_encode(&item.asset_id),
            crate::data::urlencoding_encode(&seller_cents_str),
        );

        let sell_url = "https://steamcommunity.com/market/sellitem/";
        let referer_url = format!(
            "https://steamcommunity.com/profiles/{}/inventory/",
            steam_id
        );
        let cookie_header = format!(
            "sessionid={}; steamLoginSecure={};",
            session_id, steam_login_secure
        );

        let resp_res = client
            .post(sell_url)
            .header(
                "User-Agent",
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
            )
            .header("Referer", &referer_url)
            .header("Origin", "https://steamcommunity.com")
            .header("Cookie", &cookie_header)
            .header(
                "Content-Type",
                "application/x-www-form-urlencoded; charset=UTF-8",
            )
            .body(form_body)
            .send()
            .await;

        match resp_res {
            Ok(resp) => {
                if let Ok(json) = resp.json::<serde_json::Value>().await {
                    let is_success = json
                        .get("success")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    if is_success {
                        let requires_conf = json
                            .get("requires_confirmation")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0)
                            == 1
                            || json
                                .get("needs_mobile_confirmation")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);

                        if requires_conf {
                            mobile_confirmation_count += 1;
                        }

                        total_sold += 1;
                        total_gross += gross;
                        total_net += net;
                        sold_asset_ids.push(item.asset_id.clone());

                        logger::log_success(&format!(
                            "ğŸ›’ [Market Listing] Listed '{}' at ${:.2} (Seller: ${:.2}){}",
                            item.name,
                            gross,
                            net,
                            if requires_conf {
                                " [Mobile Confirmation Required]"
                            } else {
                                ""
                            }
                        ));
                    } else {
                        error_count += 1;
                        let msg = json
                            .get("message")
                            .and_then(|m| m.as_str())
                            .unwrap_or("Listing rejected by Steam");
                        last_error = Some(msg.to_string());
                        logger::log_error(&format!(
                            "Market Listing Failed for '{}': {}",
                            item.name, msg
                        ));
                    }
                } else {
                    error_count += 1;
                    last_error = Some("Invalid response from Steam Community Market".to_string());
                }
            }
            Err(e) => {
                error_count += 1;
                last_error = Some(format!("Network request failed: {}", e));
            }
        }

        // Safe delay between market listings to prevent Steam 429
        tokio::time::sleep(Duration::from_millis(350)).await;
    }

    let mut final_mobile_conf_count: usize = mobile_confirmation_count;
    if mobile_confirmation_count > 0 {
        if let Some(ref id_sec) = identity_secret.as_deref().filter(|s| !s.trim().is_empty()) {
            let sid = if steam_id != 0 {
                steam_id
            } else {
                extract_steam_id_from_cookie(&steam_login_secure).unwrap_or(0)
            };
            if sid != 0 {
                match confirm_mobile_confirmations(
                    &session_id,
                    &steam_login_secure,
                    sid,
                    id_sec,
                    None,
                    proxy_url.as_deref(),
                )
                .await
                {
                    Ok(confirmed) if confirmed > 0 => {
                        final_mobile_conf_count = final_mobile_conf_count.saturating_sub(confirmed);
                        logger::log_success(&format!(
                            "ğŸ“± [Market Auto-Confirm] Confirmed {} listing(s) via identity_secret!",
                            confirmed
                        ));
                    }
                    Ok(_) => {}
                    Err(e) => {
                        logger::log_warn(&format!("âš ï¸ [Market Auto-Confirm] {}", e));
                    }
                }
            }
        }
    }

    BulkSellResult {
        total_sold,
        total_gross,
        total_net,
        requires_mobile_confirmation: final_mobile_conf_count > 0,
        mobile_confirmation_count: final_mobile_conf_count,
        error_count,
        error_message: last_error,
        sold_asset_ids,
    }
}

/// Fetches one inventory context and returns its asset count.
///
/// `None` means the request or JSON parse failed; `Some(0)` is a valid empty
/// inventory.
async fn fetch_inventory_context_count(
    client: &reqwest::Client,
    steam_id: u64,
    app_id: u32,
    context_id: u32,
) -> Option<usize> {
    let url = format!(
        "https://steamcommunity.com/inventory/{}/{}/{}?l=english&count=500",
        steam_id, app_id, context_id
    );
    let response = client.get(&url).send().await.ok()?;
    let json = response.json::<serde_json::Value>().await.ok()?;
    if json.get("success").and_then(|value| value.as_bool()) == Some(false) {
        return None;
    }
    let count = json
        .get("assets")
        .and_then(|assets| assets.as_array())
        .map(|assets| assets.len())
        .unwrap_or(0);
    let total = json
        .get("total_inventory_count")
        .and_then(|value| value.as_u64())
        .unwrap_or(0) as usize;
    // `assets` can be a partial page while Steam is throttling, but
    // `total_inventory_count` is authoritative. Use whichever is larger so a
    // partial payload never overwrites a good count with a smaller one.
    Some(count.max(total))
}

/// Returns a context count, retrying once when Steam suddenly reports zero
/// items for an inventory that previously had items. This happens when several
/// workers hit the community inventory endpoint at the same time (for example
/// right after a service restart) and Steam answers with an empty payload.
async fn fetch_inventory_context_count_stable(
    client: &reqwest::Client,
    steam_id: u64,
    app_id: u32,
    context_id: u32,
    previous: usize,
    label: &str,
    username: &str,
) -> usize {
    let first = fetch_inventory_context_count(client, steam_id, app_id, context_id).await;
    // Retry when the response is missing/empty or when it reports a large
    // sudden drop. Steam returns partial pages while throttling, and caching
    // one of those would leave the dashboard wrong for the whole poll interval.
    let needs_retry = match first {
        None => true,
        Some(count) => {
            (count == 0 && previous > 0)
                || (previous > 0 && count < previous && (previous - count) * 5 > previous)
        }
    };
    if !needs_retry {
        return first.unwrap_or(0);
    }

    logger::log_warn(&format!(
        "[{}] {} inventory returned {} item(s) but previously had {}; retrying once...",
        username,
        label,
        first
            .map(|count| count.to_string())
            .unwrap_or_else(|| "no".to_string()),
        previous
    ));
    tokio::time::sleep(Duration::from_secs(3)).await;
    let result = match fetch_inventory_context_count(client, steam_id, app_id, context_id).await {
        Some(count) => count,
        None => first.unwrap_or(previous),
    };

    // Steam can answer with empty payloads for a long time while throttling.
    // Only accept a zero once the account has reported empty on three separate
    // polls spanning at least 30 minutes; until then keep the last good count.
    let key = (steam_id, app_id, context_id);
    let (streak, first_empty) = {
        let mut map = zero_streaks()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let entry = map.entry(key).or_insert((0, Instant::now()));
        if result == 0 && previous > 0 {
            if entry.0 == 0 {
                entry.1 = Instant::now();
            }
            entry.0 += 1;
            (entry.0, entry.1)
        } else {
            *entry = (0, Instant::now());
            (0, Instant::now())
        }
    };

    let confirmed_empty = streak >= 3 && first_empty.elapsed() >= Duration::from_secs(30 * 60);
    if result == 0 && previous > 0 && !confirmed_empty {
        logger::log_warn(&format!(
            "[{}] {} inventory still empty after retry; keeping previous count {}",
            username, label, previous
        ));
        previous
    } else {
        result
    }
}

pub async fn check_inventory_tracker(
    username: String,
    steam_id: u64,
    proxy_url: Option<String>,
) -> Option<AccountInventoryInfo> {
    if steam_id == 0 {
        return None;
    }

    let client = build_http_client(proxy_url);

    let previous = get_account_inventory(steam_id);
    let previous_cards = previous.as_ref().map(|info| info.card_count).unwrap_or(0);
    let previous_cs2 = previous.as_ref().map(|info| info.cs2_items).unwrap_or(0);
    let previous_tf2 = previous.as_ref().map(|info| info.tf2_items).unwrap_or(0);

    // 1. Steam Community inventory (753/6 - cards, badges)
    // 2. CS2 inventory (730/2)
    // 3. TF2 inventory (440/2)
    let card_count = fetch_inventory_context_count_stable(
        &client,
        steam_id,
        753,
        6,
        previous_cards,
        "cards",
        &username,
    )
    .await;
    let cs2_count = fetch_inventory_context_count_stable(
        &client,
        steam_id,
        730,
        2,
        previous_cs2,
        "CS2",
        &username,
    )
    .await;
    let tf2_count = fetch_inventory_context_count_stable(
        &client,
        steam_id,
        440,
        2,
        previous_tf2,
        "TF2",
        &username,
    )
    .await;

    let total = card_count + cs2_count + tf2_count;
    let now_str = chrono::Local::now().format("%H:%M:%S").to_string();

    let old_info = get_account_inventory(steam_id);
    if let Some(ref prev) = old_info {
        let global_settings = crate::data::get_global_settings();
        if prev.card_count > 0 && card_count > prev.card_count {
            let diff = card_count - prev.card_count;
            logger::log_success(&format!(
                "ğŸƒ [CARD DROP] [{}] +{} new trading card(s) dropped! Total: {} cards",
                username, diff, card_count
            ));
            if global_settings.telegram_notify_cards {
                let tpl = if global_settings.telegram_card_template.trim().is_empty() {
                    "ğŸƒ *[Trading Card Dropped!]* [{account}]\nğŸ® *Game:* {game}\nğŸ’ *Card:* {card}\nğŸ’° *Market Price:* {price}"
                } else {
                    global_settings.telegram_card_template.as_str()
                };
                let msg = crate::data::format_notification_template(
                    tpl,
                    &username,
                    "Steam Inventory",
                    &format!("+{} card(s) (Total: {})", diff, card_count),
                    "-",
                    "-",
                );
                crate::telegram::send_telegram_alert(&msg);
            }
        }
        let has_new_items = total > prev.total_items;
        let has_new_cards = card_count > prev.card_count;
        if (global_settings.auto_send_all_items_to_main && has_new_items)
            || (global_settings.auto_send_drops_to_main && has_new_cards)
        {
            let all_items = global_settings.auto_send_all_items_to_main;
            let user_c = username.clone();
            tokio::spawn(async move {
                trigger_auto_send_to_main(steam_id, user_c, all_items).await;
            });
        }
    }

    logger::log_info(&format!(
        "[{}] Inventory check: {} item(s) - {} cards, {} CS2, {} TF2",
        username, total, card_count, cs2_count, tf2_count
    ));

    let info = AccountInventoryInfo {
        steam_id,
        total_items: total,
        card_count,
        cs2_items: cs2_count,
        tf2_items: tf2_count,
        estimated_value_str: format!("{} items", total),
        last_checked: now_str,
    };

    if let Ok(mut c) = get_cache().lock() {
        c.insert(steam_id, info.clone());
        save_inventory_counts_to_disk(&*c);
    }

    Some(info)
}

static AUTO_SEND_COOLDOWN: OnceLock<Mutex<HashMap<u64, std::time::Instant>>> = OnceLock::new();

/// Sends newly arrived tradable items (cards only or all items) from an alt account
/// to the configured Target Main Account, debounced per account to batch simultaneous drops.
pub async fn trigger_auto_send_to_main(my_steam_id: u64, username: String, all_items: bool) {
    let global_settings = crate::data::get_global_settings();
    if my_steam_id == 0
        || global_settings.auto_send_main_steam_id == 0
        || my_steam_id == global_settings.auto_send_main_steam_id
    {
        return;
    }

    {
        let map = AUTO_SEND_COOLDOWN.get_or_init(|| Mutex::new(HashMap::new()));
        if let Ok(mut guard) = map.lock() {
            let now = std::time::Instant::now();
            if let Some(last) = guard.get(&my_steam_id) {
                if now.duration_since(*last) < Duration::from_secs(45) {
                    return;
                }
            }
            guard.insert(my_steam_id, now);
        }
    }

    let mut source_tok: Option<String> = None;
    let mut source_proxy: Option<String> = None;
    let mut source_id_secret: Option<String> = None;
    for arc in crate::telegram::get_runtime_accounts() {
        if let Ok(a) = arc.lock() {
            if a.steam_id == my_steam_id || a.username == username {
                source_tok = a.refresh_token.clone();
                source_proxy = a.proxy.clone();
                source_id_secret = a.identity_secret.clone();
                break;
            }
        }
    }

    if source_tok
        .as_deref()
        .map(|t| t.trim().is_empty())
        .unwrap_or(true)
    {
        return;
    }

    let target_sid = global_settings.auto_send_main_steam_id;
    let trade_url = if global_settings.auto_send_main_trade_url.trim().is_empty() {
        None
    } else {
        Some(global_settings.auto_send_main_trade_url.trim().to_string())
    };

    let inv = fetch_detailed_inventory(my_steam_id, source_proxy.clone()).await;
    let items_to_send: Vec<_> = inv
        .into_iter()
        .filter(|it| {
            it.tradable
                && (all_items || it.app_id == 753)
                && crate::trade_rules::is_item_allowed_for_trade(it, &global_settings)
        })
        .collect();

    if items_to_send.is_empty() {
        return;
    }

    let label = if all_items {
        "Auto-Send Items"
    } else {
        "Auto-Send Cards"
    };
    let batch = execute_consolidate_trade_chunked(
        username.clone(),
        format!("Main ({})", target_sid),
        target_sid,
        trade_url,
        items_to_send,
        source_tok,
        source_proxy,
        source_id_secret,
        global_settings.trade_chunk_size,
        Some(&global_settings),
    )
    .await;
    if batch.summary.succeeded_chunks > 0 {
        invalidate_inventory_cache(my_steam_id);
        logger::log_success(&format!(
            "ğŸ“¦ [{}] Chunk batch finished ({}): {}/{} chunks OK, {} item(s) sent",
            label,
            username,
            batch.summary.succeeded_chunks,
            batch.summary.total_chunks,
            batch.summary.total_items_sent
        ));
    } else if let Some(first_err) = batch
        .results
        .iter()
        .find(|r| r.status == TradeOfferStatus::Error)
    {
        logger::log_warn(&format!("ğŸ“¦ [{}] {}", label, first_err.message));
    }
}

/// Asynchronously fetch Steam profile avatar URL (supporting static and animated avatars / GIF)
pub async fn fetch_account_avatar(steam_id: u64, proxy_url: Option<String>) -> Option<String> {
    if steam_id == 0 {
        return None;
    }
    let account_id = (steam_id & 0xFFFFFFFF) as u32;
    let url = format!("https://steamcommunity.com/miniprofile/{}/json", account_id);

    let client = if let Some(proxy_str) = proxy_url.filter(|p| !p.trim().is_empty()) {
        if let Ok(proxy) = reqwest::Proxy::all(proxy_str) {
            crate::http_client::builder()
                .proxy(proxy)
                .timeout(Duration::from_secs(8))
                .build()
                .unwrap_or_else(|_| crate::http_client::get_client().clone())
        } else {
            crate::http_client::builder()
                .timeout(Duration::from_secs(8))
                .build()
                .unwrap_or_else(|_| crate::http_client::get_client().clone())
        }
    } else {
        crate::http_client::builder()
            .timeout(Duration::from_secs(8))
            .build()
            .unwrap_or_else(|_| crate::http_client::get_client().clone())
    };

    if let Ok(resp) = client
        .get(&url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
        )
        .header("Referer", "https://steamcommunity.com/")
        .send()
        .await
    {
        if let Ok(json) = resp.json::<serde_json::Value>().await {
            // Check animated avatar first if available
            if let Some(anim) = json.get("animated_avatar").and_then(|v| v.as_str()) {
                if !anim.is_empty() {
                    return Some(anim.to_string());
                }
            }
            if let Some(av) = json.get("avatar_url").and_then(|v| v.as_str()) {
                if !av.is_empty() {
                    return Some(av.to_string());
                }
            }
        }
    }
    None
}

static OWNED_GAMES_CACHE: OnceLock<Mutex<HashMap<u64, Vec<crate::data::GameEntry>>>> =
    OnceLock::new();

fn get_owned_games_cache() -> &'static Mutex<HashMap<u64, Vec<crate::data::GameEntry>>> {
    OWNED_GAMES_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn store_owned_games_cache(steam_id: u64, games: Vec<crate::data::GameEntry>) {
    if let Ok(mut c) = get_owned_games_cache().lock() {
        c.insert(steam_id, games);
    }
}

pub fn get_cached_owned_games(steam_id: u64) -> Vec<crate::data::GameEntry> {
    if let Ok(c) = get_owned_games_cache().lock() {
        if let Some(games) = c.get(&steam_id) {
            return games.clone();
        }
    }
    Vec::new()
}

/// Asynchronously fetch games owned by the account
pub async fn fetch_account_owned_games_force(
    steam_id: u64,
    proxy_url: Option<String>,
) -> Vec<crate::data::GameEntry> {
    fetch_account_owned_games_internal(steam_id, proxy_url, true).await
}

pub async fn fetch_account_owned_games(
    steam_id: u64,
    proxy_url: Option<String>,
) -> Vec<crate::data::GameEntry> {
    fetch_account_owned_games_internal(steam_id, proxy_url, false).await
}

async fn fetch_account_owned_games_internal(
    steam_id: u64,
    proxy_url: Option<String>,
    force: bool,
) -> Vec<crate::data::GameEntry> {
    if steam_id == 0 {
        return Vec::new();
    }

    if !force {
        let cached = get_cached_owned_games(steam_id);
        if !cached.is_empty() {
            return cached;
        }
    }

    let mut games_map: HashMap<u32, String> = HashMap::new();

    // 1. Check runtime accounts
    let container = crate::telegram::get_runtime_accounts();
    for arc in container {
        if let Ok(a) = arc.lock() {
            if (a.steam_id == steam_id || a.steam_id == 0) && !a.owned_games.is_empty() {
                for g in &a.owned_games {
                    games_map.insert(g.app_id, g.name.clone());
                }
            }
        }
    }

    // 2. Fetch badges pages (p=1 to 4)
    let client = build_http_client(proxy_url.clone());
    for page in 1..=4 {
        let url = format!(
            "https://steamcommunity.com/profiles/{}/badges/?p={}",
            steam_id, page
        );
        if let Ok(resp) = client.get(&url)
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/122.0.0.0 Safari/537.36")
            .send()
            .await
        {
            if let Ok(html) = resp.text().await {
                let rows: Vec<&str> = html.split("badge_row ").collect();
                if rows.len() <= 1 {
                    break;
                }
                let mut found_page = false;
                for r in &rows[1..] {
                    if let Some(pos) = r.find("/gamecards/") {
                        let sub = &r[pos + 11..];
                        if let Some(slash_pos) = sub.find('/') {
                            if let Ok(appid) = sub[..slash_pos].parse::<u32>() {
                                if let Some(t_idx) = r.find("badge_title\">") {
                                    let sub_title = &r[t_idx + 13..];
                                    if let Some(end_idx) = sub_title.find("</div>") {
                                        let raw_name = sub_title[..end_idx]
                                            .split("&nbsp;")
                                            .next()
                                            .unwrap_or("")
                                            .replace("&amp;", "&")
                                            .replace("&quot;", "\"")
                                            .replace("&#39;", "'")
                                            .trim()
                                            .to_string();
                                        if !raw_name.is_empty() && !raw_name.contains("badge_view_details") {
                                            games_map.entry(appid).or_insert(raw_name);
                                            found_page = true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if !found_page {
                    break;
                }
            }
        }
    }

    // 3. Include games from inventory items
    let inv_items = get_cached_detailed_inventory(steam_id);
    for item in inv_items {
        if item.app_id > 0 && !item.game_name.is_empty() && item.game_name != "Steam" {
            games_map.entry(item.app_id).or_insert(item.game_name);
        }
    }

    // 4. Fallback essentials
    games_map
        .entry(730)
        .or_insert_with(|| "Counter-Strike 2".to_string());
    games_map
        .entry(440)
        .or_insert_with(|| "Team Fortress 2".to_string());
    games_map.entry(570).or_insert_with(|| "Dota 2".to_string());

    let mut result: Vec<crate::data::GameEntry> = games_map
        .into_iter()
        .map(|(app_id, name)| crate::data::GameEntry::new(app_id, name))
        .collect();

    result.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    store_owned_games_cache(steam_id, result.clone());
    result
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TradeOfferStatus {
    Sent,
    PendingConfirmation,
    Error,
}

#[derive(Debug, Clone)]
pub struct ConsolidateTradeResult {
    pub source_username: String,
    pub target_username: String,
    pub item_count: usize,
    pub trade_offer_id: Option<String>,
    pub status: TradeOfferStatus,
    pub message: String,
}

/// Sends a Steam Trade Offer from a source alt account to a target main account.
/// When `source_identity_secret` is provided and Steam requires mobile confirmation, automatically approves via `mobileconf`.
pub async fn execute_consolidate_trade(
    source_username: String,
    target_username: String,
    target_steam_id: u64,
    trade_url: Option<String>,
    items: Vec<InventoryItem>,
    source_refresh_token: Option<String>,
    proxy_url: Option<String>,
    source_identity_secret: Option<String>,
) -> ConsolidateTradeResult {
    let item_count = items.len();
    if item_count == 0 {
        return ConsolidateTradeResult {
            source_username,
            target_username,
            item_count: 0,
            trade_offer_id: None,
            status: TradeOfferStatus::Error,
            message: "No tradable items selected.".to_string(),
        };
    }

    let token = match source_refresh_token.filter(|t| !t.trim().is_empty()) {
        Some(t) => t,
        None => {
            return ConsolidateTradeResult {
                source_username,
                target_username,
                item_count,
                trade_offer_id: None,
                status: TradeOfferStatus::Error,
                message: "Source account has no saved Steam session token (QR login required)."
                    .to_string(),
            };
        }
    };

    let (session_id, steam_login_secure) =
        match get_steam_web_session(&token, proxy_url.as_deref()).await {
            Ok(s) => s,
            Err(e) => {
                return ConsolidateTradeResult {
                    source_username,
                    target_username,
                    item_count,
                    trade_offer_id: None,
                    status: TradeOfferStatus::Error,
                    message: format!("Steam Web Auth failed: {}", e),
                };
            }
        };

    // Parse partner & token from trade_url if provided, else use target_steam_id
    let mut trade_token = String::new();
    let mut partner_account_id: u64 = if target_steam_id > 76561197960265728 {
        target_steam_id - 76561197960265728
    } else {
        target_steam_id
    };

    if let Some(ref url) = trade_url {
        let clean_url = url.trim().split('#').next().unwrap_or("");
        if let Some(q_pos) = clean_url.find('?') {
            for pair in clean_url[q_pos + 1..].split('&') {
                if let Some((k, v)) = pair.split_once('=') {
                    let val = v.trim();
                    if k == "partner" {
                        if let Ok(p) = val.parse::<u64>() {
                            partner_account_id = p;
                        }
                    } else if k == "token" {
                        trade_token = val.to_string();
                    }
                }
            }
        }
    }

    if partner_account_id == 0 {
        return ConsolidateTradeResult {
            source_username,
            target_username,
            item_count,
            trade_offer_id: None,
            status: TradeOfferStatus::Error,
            message: "Target SteamID or Trade URL is invalid.".to_string(),
        };
    }

    let assets_json: Vec<serde_json::Value> = items
        .iter()
        .map(|it| {
            let ctx_id = if it.app_id == 753 { "6" } else { "2" };
            serde_json::json!({
                "appid": it.app_id,
                "contextid": ctx_id,
                "amount": it.amount.max(1),
                "assetid": it.asset_id,
            })
        })
        .collect();

    let json_tradeoffer = serde_json::json!({
        "newversion": true,
        "version": 4,
        "me": {
            "assets": assets_json,
            "currency": [],
            "ready": false
        },
        "them": {
            "assets": [],
            "currency": [],
            "ready": false
        }
    })
    .to_string();

    let mut params = serde_json::json!({});
    if !trade_token.is_empty() {
        params["trade_offer_access_token"] = serde_json::json!(trade_token);
    }

    let partner_steamid64 = partner_account_id + 76561197960265728;
    let referer = if let Some(ref url) = trade_url {
        if !url.trim().is_empty() {
            url.clone()
        } else {
            format!(
                "https://steamcommunity.com/tradeoffer/new/?partner={}",
                partner_account_id
            )
        }
    } else {
        format!(
            "https://steamcommunity.com/tradeoffer/new/?partner={}",
            partner_account_id
        )
    };

    let mut active_session_id = session_id;
    let mut cookies: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    cookies.insert("steamLoginSecure".to_string(), steam_login_secure.clone());

    let build_cookie_header = |map: &std::collections::BTreeMap<String, String>| -> String {
        map.iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect::<Vec<_>>()
            .join("; ")
    };

    let absorb_set_cookies = |headers: &reqwest::header::HeaderMap,
                              map: &mut std::collections::BTreeMap<String, String>,
                              sid: &mut String| {
        for ch in headers.get_all(reqwest::header::SET_COOKIE) {
            if let Ok(cs) = ch.to_str() {
                if let Some(kv) = cs.split(';').next() {
                    if let Some((k, v)) = kv.split_once('=') {
                        let key = k.trim();
                        let val = v.trim();
                        if val.is_empty() || val == "deleted" {
                            map.remove(key);
                        } else {
                            map.insert(key.to_string(), val.to_string());
                            if key == "sessionid" {
                                *sid = val.to_string();
                            }
                        }
                    }
                }
            }
        }
    };

    // Keep cookie_store(false) so manual Cookie header never duplicates/conflicts with reqwest's internal jar
    let mut client_builder = crate::http_client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .cookie_store(false)
        .timeout(Duration::from_secs(15));
    if let Some(ref p) = proxy_url.as_deref().filter(|s| !s.trim().is_empty()) {
        if let Ok(prx) = reqwest::Proxy::all(*p) {
            client_builder = client_builder.proxy(prx);
        }
    }
    let client = client_builder
        .build()
        .unwrap_or_else(|_| crate::http_client::get_client().clone());

    // Step 1: Hit steamcommunity.com home WITHOUT sessionid first so Steam issues a canonical sessionid matching steamLoginSecure
    if let Ok(home_resp) = client
        .get("https://steamcommunity.com/")
        .header("Cookie", build_cookie_header(&cookies))
        .send()
        .await
    {
        absorb_set_cookies(home_resp.headers(), &mut cookies, &mut active_session_id);
    }
    cookies
        .entry("sessionid".to_string())
        .or_insert_with(|| active_session_id.clone());

    // Step 2: Preflight GET on tradeoffer page so Steam validates friendship / trade token / cooldown
    if let Ok(pre_resp) = client
        .get(&referer)
        .header("Cookie", build_cookie_header(&cookies))
        .send()
        .await
    {
        absorb_set_cookies(pre_resp.headers(), &mut cookies, &mut active_session_id);
        if let Ok(html) = pre_resp.text().await {
            if html.contains("g_steamID = false") || html.contains("steamcommunity.com/login/home")
            {
                return ConsolidateTradeResult {
                    source_username,
                    target_username,
                    item_count,
                    trade_offer_id: None,
                    status: TradeOfferStatus::Error,
                    message: "Steam web session is not logged in. Please re-login via QR code for this account.".to_string(),
                };
            }
            if let Some(err_idx) = html.find("id=\"error_msg\"") {
                let slice = &html[err_idx..];
                if let Some(gt) = slice.find('>') {
                    if let Some(end) = slice[gt + 1..].find("</div>") {
                        let raw = &slice[gt + 1..gt + 1 + end];
                        let cleaned = strip_html_tags(raw);
                        if !cleaned.is_empty() {
                            return ConsolidateTradeResult {
                                source_username,
                                target_username,
                                item_count,
                                trade_offer_id: None,
                                status: TradeOfferStatus::Error,
                                message: format!("Steam Trade Error: {}", cleaned),
                            };
                        }
                    }
                }
            }
        }
    }
    cookies.insert("sessionid".to_string(), active_session_id.clone());
    let cookie_header = build_cookie_header(&cookies);

    let form_body = format!(
        "sessionid={}&serverid=1&partner={}&tradeoffermessage={}&json_tradeoffer={}&captcha=&trade_offer_create_params={}",
        crate::data::urlencoding_encode(&active_session_id),
        partner_steamid64,
        crate::data::urlencoding_encode("SupBooster Consolidate Trade"),
        crate::data::urlencoding_encode(&json_tradeoffer),
        crate::data::urlencoding_encode(&params.to_string()),
    );

    let resp = client
        .post("https://steamcommunity.com/tradeoffer/new/send")
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .header("Accept", "application/json, text/javascript, */*; q=0.01")
        .header("X-Requested-With", "XMLHttpRequest")
        .header("Referer", &referer)
        .header("Origin", "https://steamcommunity.com")
        .header("Cookie", &cookie_header)
        .header("Content-Type", "application/x-www-form-urlencoded; charset=UTF-8")
        .body(form_body)
        .send()
        .await;

    match resp {
        Ok(r) => {
            let status_code = r.status().as_u16();
            let body_text = r.text().await.unwrap_or_default();
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(&body_text) {
                if let Some(offer_id) = json.get("tradeofferid").and_then(|v| v.as_str()) {
                    let needs_conf = json
                        .get("needs_mobile_confirmation")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false)
                        || json
                            .get("needs_email_confirmation")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                    let mut final_status = if needs_conf {
                        TradeOfferStatus::PendingConfirmation
                    } else {
                        TradeOfferStatus::Sent
                    };
                    let mut final_msg = if needs_conf {
                        format!(
                            "Offer #{} created â€” Mobile/Email confirmation required.",
                            offer_id
                        )
                    } else {
                        format!("Offer #{} sent successfully!", offer_id)
                    };

                    if needs_conf {
                        if let Some(ref id_sec) = source_identity_secret
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                        {
                            if let Some(src_sid) = extract_steam_id_from_cookie(&steam_login_secure)
                            {
                                tokio::time::sleep(Duration::from_millis(650)).await;
                                match confirm_mobile_confirmations(
                                    &active_session_id,
                                    &steam_login_secure,
                                    src_sid,
                                    id_sec,
                                    Some(offer_id),
                                    proxy_url.as_deref(),
                                )
                                .await
                                {
                                    Ok(confirmed) if confirmed > 0 => {
                                        final_status = TradeOfferStatus::Sent;
                                        final_msg = format!(
                                            "Offer #{} sent & auto-confirmed via identity_secret!",
                                            offer_id
                                        );
                                        logger::log_success(&format!(
                                            "ğŸ“± [Consolidate Auto-Confirm] Offer #{} approved via identity_secret ({})",
                                            offer_id, source_username
                                        ));
                                    }
                                    Ok(_) => {
                                        final_msg = format!(
                                            "Offer #{} created â€” no matching mobile confirmation found yet; confirm on phone.",
                                            offer_id
                                        );
                                    }
                                    Err(e) => {
                                        logger::log_warn(&format!(
                                            "âš ï¸ [Consolidate Auto-Confirm] {} ({})",
                                            e, source_username
                                        ));
                                        final_msg = format!(
                                            "Offer #{} created â€” auto-confirm failed ({}); confirm on phone.",
                                            offer_id, e
                                        );
                                    }
                                }
                            }
                        }
                    }

                    // Remove offered assets from cached inventories so they cannot be re-sent as stale assets
                    let sent_ids: std::collections::HashSet<&str> =
                        items.iter().map(|it| it.asset_id.as_str()).collect();
                    if let Ok(mut cache) = get_detailed_cache().lock() {
                        for inv in cache.values_mut() {
                            inv.items
                                .retain(|it| !sent_ids.contains(it.asset_id.as_str()));
                        }
                    }
                    logger::log_success(&format!(
                        "ğŸ“¦ [Consolidate] Trade Offer #{} created ({} -> {}, {} items)",
                        offer_id, source_username, target_username, item_count
                    ));
                    ConsolidateTradeResult {
                        source_username,
                        target_username,
                        item_count,
                        trade_offer_id: Some(offer_id.to_string()),
                        status: final_status,
                        message: final_msg,
                    }
                } else {
                    let raw_err = json
                        .get("strError")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Trade offer rejected by Steam")
                        .to_string();
                    let err_msg = if raw_err.contains("(15)") {
                        if trade_token.is_empty() {
                            format!("{} â€” Steam AccessDenied: accounts may not be friends (paste Target Trade URL with token), trade-restricted, or too many pending offers.", raw_err)
                        } else {
                            format!("{} â€” Steam AccessDenied: invalid/expired Trade URL token, trade restriction/hold, or pending offer limit.", raw_err)
                        }
                    } else if raw_err.contains("(11)") {
                        format!("{} â€” Steam InvalidState: item may be trade-locked/unavailable or already in a pending offer (refresh inventories & check Steam Trades).", raw_err)
                    } else {
                        raw_err
                    };
                    logger::log_error(&format!(
                        "ğŸ“¦ [Consolidate] Failed ({} -> {}): {}",
                        source_username, target_username, err_msg
                    ));
                    ConsolidateTradeResult {
                        source_username,
                        target_username,
                        item_count,
                        trade_offer_id: None,
                        status: TradeOfferStatus::Error,
                        message: err_msg,
                    }
                }
            } else {
                let cleaned = strip_html_tags(&body_text);
                let snippet: String = cleaned.chars().take(160).collect();
                let detail = if snippet.is_empty() {
                    format!("HTTP {} (empty response â€” check if accounts are Steam friends or paste target Trade URL)", status_code)
                } else {
                    format!("HTTP {}: {}", status_code, snippet)
                };
                logger::log_error(&format!(
                    "ğŸ“¦ [Consolidate] Non-JSON ({} -> {}): {}",
                    source_username, target_username, detail
                ));
                ConsolidateTradeResult {
                    source_username,
                    target_username,
                    item_count,
                    trade_offer_id: None,
                    status: TradeOfferStatus::Error,
                    message: detail,
                }
            }
        }
        Err(e) => ConsolidateTradeResult {
            source_username,
            target_username,
            item_count,
            trade_offer_id: None,
            status: TradeOfferStatus::Error,
            message: format!("Network error: {}", e),
        },
    }
}

#[derive(Debug, Clone)]
pub struct ChunkedConsolidateSummary {
    pub results: Vec<ConsolidateTradeResult>,
    pub summary: crate::trade_rules::ChunkBatchSummary,
    pub sent_asset_ids: Vec<String>,
}

fn is_retryable_trade_error(msg: &str) -> bool {
    let low = msg.to_lowercase();
    low.contains("429")
        || low.contains("401")
        || low.contains("rate limit")
        || low.contains("too many requests")
        || low.contains("unauthorized")
        || low.contains("network error")
        || low.contains("timed out")
}

/// Sends a large trade offer batch in configurable chunk sizes with rate-limit jitter,
/// 429/401 exponential backoff + web-session refresh retry, structured logging, and Telegram summary.
pub async fn execute_consolidate_trade_chunked(
    source_username: String,
    target_username: String,
    target_steam_id: u64,
    trade_url: Option<String>,
    items: Vec<InventoryItem>,
    source_refresh_token: Option<String>,
    proxy_url: Option<String>,
    source_identity_secret: Option<String>,
    chunk_size: usize,
    settings: Option<&crate::data::AppSettings>,
) -> ChunkedConsolidateSummary {
    let filtered: Vec<InventoryItem> = items
        .into_iter()
        .filter(|it| {
            it.tradable
                && settings
                    .map(|s| crate::trade_rules::is_item_allowed_for_trade(it, s))
                    .unwrap_or(true)
        })
        .collect();

    if filtered.is_empty() {
        return ChunkedConsolidateSummary {
            results: vec![ConsolidateTradeResult {
                source_username,
                target_username,
                item_count: 0,
                trade_offer_id: None,
                status: TradeOfferStatus::Error,
                message: "No tradable & unlocked items matched the active trade rules.".to_string(),
            }],
            summary: crate::trade_rules::ChunkBatchSummary::default(),
            sent_asset_ids: Vec::new(),
        };
    }

    let chunks = crate::trade_rules::plan_trade_chunks(&filtered, chunk_size);
    let total_chunks = chunks.len();
    let mut results = Vec::with_capacity(total_chunks);
    let mut summary = crate::trade_rules::ChunkBatchSummary::default();
    let mut sent_asset_ids = Vec::new();

    logger::log_info(&format!(
        "ğŸ“¦ [Chunked Trade] {} -> {}: {} item(s) split into {} chunk(s) (max {}/chunk)",
        source_username,
        target_username,
        filtered.len(),
        total_chunks,
        chunk_size.clamp(1, 255)
    ));

    const MAX_RETRIES: u32 = 3;
    for (idx, chunk) in chunks.into_iter().enumerate() {
        let chunk_num = idx + 1;
        let chunk_items_len = chunk.len();
        if idx > 0 {
            let pause = crate::trade_rules::compute_chunk_delay(idx, 0);
            logger::log_info(&format!(
                "â³ [Chunk {}/{}] Waiting {:.2}s before next Steam offer ({} -> {})...",
                chunk_num,
                total_chunks,
                pause.as_secs_f32(),
                source_username,
                target_username
            ));
            tokio::time::sleep(pause).await;
        }

        let mut attempt: u32 = 0;
        let mut final_res = loop {
            let res = execute_consolidate_trade(
                source_username.clone(),
                target_username.clone(),
                target_steam_id,
                trade_url.clone(),
                chunk.clone(),
                source_refresh_token.clone(),
                proxy_url.clone(),
                source_identity_secret.clone(),
            )
            .await;

            if res.status != TradeOfferStatus::Error
                || attempt >= MAX_RETRIES
                || !is_retryable_trade_error(&res.message)
            {
                break res;
            }
            attempt += 1;
            let backoff = crate::trade_rules::compute_chunk_delay(idx, attempt);
            logger::log_warn(&format!(
                "ğŸ”„ [Chunk {}/{}] Retry {}/{} in {:.1}s due to Steam 429/401/network ({}): {}",
                chunk_num,
                total_chunks,
                attempt,
                MAX_RETRIES,
                backoff.as_secs_f32(),
                source_username,
                res.message
            ));
            tokio::time::sleep(backoff).await;
        };

        let ok = final_res.status != TradeOfferStatus::Error;
        summary.record_chunk(ok, chunk_items_len);
        if ok {
            for it in &chunk {
                sent_asset_ids.push(it.asset_id.clone());
            }
        }
        final_res.message = format!(
            "[Chunk {}/{}, {} items] {}",
            chunk_num, total_chunks, chunk_items_len, final_res.message
        );
        if ok {
            logger::log_success(&format!(
                "âœ… [Chunk {}/{}] {} -> {}: {}",
                chunk_num, total_chunks, source_username, target_username, final_res.message
            ));
        } else {
            logger::log_error(&format!(
                "âŒ [Chunk {}/{}] {} -> {}: {}",
                chunk_num, total_chunks, source_username, target_username, final_res.message
            ));
        }
        results.push(final_res);
    }

    let summary_line = format!(
        "ğŸ“¦ Chunked Trade Summary ({} -> {}): {}/{} chunk(s) OK, {} failed, {} item(s) sent.",
        source_username,
        target_username,
        summary.succeeded_chunks,
        summary.total_chunks,
        summary.failed_chunks,
        summary.total_items_sent
    );
    if summary.failed_chunks == 0 {
        logger::log_success(&summary_line);
    } else {
        logger::log_warn(&summary_line);
    }
    if settings.map(|s| s.telegram_enabled).unwrap_or(false) {
        crate::telegram::send_telegram_alert(&summary_line);
    }

    ChunkedConsolidateSummary {
        results,
        summary,
        sent_asset_ids,
    }
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_steam_id_from_cookie(steam_login_secure: &str) -> Option<u64> {
    let raw = steam_login_secure
        .split("%7C")
        .next()
        .and_then(|s| s.split('|').next())
        .unwrap_or("")
        .trim();
    raw.parse::<u64>().ok().filter(|&id| id > 76561197960265728)
}

fn generate_confirmation_key(
    secret_bytes: &[u8],
    time_secs: u64,
    tag: &str,
) -> Result<String, String> {
    use base64::Engine as _;
    use hmac::{Hmac, Mac};
    use sha1::Sha1;

    type HmacSha1 = Hmac<Sha1>;
    let mut mac = HmacSha1::new_from_slice(secret_bytes)
        .map_err(|e| format!("Invalid identity_secret: {}", e))?;
    mac.update(&time_secs.to_be_bytes());
    mac.update(tag.as_bytes());
    let digest = mac.finalize().into_bytes();
    Ok(base64::engine::general_purpose::STANDARD.encode(digest))
}

fn derive_device_id(steam_id: u64) -> String {
    use sha1::{Digest, Sha1};
    let mut hasher = Sha1::new();
    hasher.update(steam_id.to_string().as_bytes());
    let hash = hasher.finalize();
    let hex: String = hash.iter().map(|b| format!("{:02x}", b)).collect();
    format!(
        "android:{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// Fetches the Trade URL for an account using its active Steam Web session (`refresh_token`).
pub async fn fetch_account_trade_url(
    refresh_token: String,
    proxy_url: Option<String>,
) -> Result<String, String> {
    if refresh_token.trim().is_empty() {
        return Err("Account has no Steam session token (QR login required).".to_string());
    }
    let (session_id, steam_login_secure) =
        get_steam_web_session(&refresh_token, proxy_url.as_deref()).await?;
    let cookie_header = format!(
        "sessionid={}; steamLoginSecure={};",
        session_id, steam_login_secure
    );

    let mut client_builder = crate::http_client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .cookie_store(false)
        .timeout(Duration::from_secs(12));
    if let Some(ref p) = proxy_url.as_deref().filter(|s| !s.trim().is_empty()) {
        if let Ok(prx) = reqwest::Proxy::all(*p) {
            client_builder = client_builder.proxy(prx);
        }
    }
    let client = client_builder
        .build()
        .unwrap_or_else(|_| crate::http_client::get_client().clone());

    let resp = client
        .get("https://steamcommunity.com/my/tradeoffers/privacy")
        .header("Cookie", &cookie_header)
        .send()
        .await
        .map_err(|e| format!("Network error fetching Trade URL: {}", e))?;

    let html = resp
        .text()
        .await
        .map_err(|e| format!("Failed reading Trade URL page: {}", e))?;

    let needle = "https://steamcommunity.com/tradeoffer/new/?partner=";
    if let Some(start) = html.find(needle) {
        let rest = &html[start..];
        let end = rest
            .find(|c: char| c == '"' || c == '\'' || c == '<' || c.is_whitespace())
            .unwrap_or(rest.len());
        let found = rest[..end].replace("&amp;", "&").trim().to_string();
        if found.contains("token=") {
            return Ok(found);
        }
    }

    Err(
        "Could not locate Trade URL on Steam privacy page (session may need QR re-login)."
            .to_string(),
    )
}

/// Automatically approves pending Steam Mobile Confirmations using a Base64 `identity_secret`.
/// If `target_creator_id` is Some(offer_id), confirms only confirmations matching that trade offer ID (if present).
pub async fn confirm_mobile_confirmations(
    session_id: &str,
    steam_login_secure: &str,
    steam_id: u64,
    identity_secret_b64: &str,
    target_creator_id: Option<&str>,
    proxy_url: Option<&str>,
) -> Result<usize, String> {
    use base64::Engine as _;

    let secret_bytes = base64::engine::general_purpose::STANDARD
        .decode(identity_secret_b64.trim())
        .map_err(|e| format!("Invalid Base64 identity_secret: {}", e))?;

    let time_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    let conf_key = generate_confirmation_key(&secret_bytes, time_secs, "conf")?;
    let device_id = derive_device_id(steam_id);

    let mut client_builder = crate::http_client::builder()
        .user_agent("Dalvik/2.1.0 (Linux; U; Android 13; Steam App / 3.6.0)")
        .cookie_store(false)
        .timeout(Duration::from_secs(12));
    if let Some(p) = proxy_url.filter(|s| !s.trim().is_empty()) {
        if let Ok(prx) = reqwest::Proxy::all(p) {
            client_builder = client_builder.proxy(prx);
        }
    }
    let client = client_builder
        .build()
        .unwrap_or_else(|_| crate::http_client::get_client().clone());

    let cookie_header = format!(
        "sessionid={}; steamLoginSecure={}; mobileClient=android; mobileClientVersion=777777 3.6.0;",
        session_id, steam_login_secure
    );

    let list_url = format!(
        "https://steamcommunity.com/mobileconf/getlist?p={}&a={}&k={}&t={}&m=react&tag=conf",
        crate::data::urlencoding_encode(&device_id),
        steam_id,
        crate::data::urlencoding_encode(&conf_key),
        time_secs
    );

    let list_resp = client
        .get(&list_url)
        .header("Cookie", &cookie_header)
        .send()
        .await
        .map_err(|e| format!("MobileConf list request failed: {}", e))?;

    let body = list_resp
        .text()
        .await
        .map_err(|e| format!("MobileConf read failed: {}", e))?;

    let json: serde_json::Value = serde_json::from_str(&body).map_err(|_| {
        "Unexpected response from Steam mobileconf/getlist (check identity_secret or session)"
            .to_string()
    })?;

    if !json
        .get("success")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        let msg = json
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Steam rejected mobileconf/getlist (verify identity_secret)");
        return Err(msg.to_string());
    }

    let confs = match json.get("conf").and_then(|v| v.as_array()) {
        Some(arr) => arr,
        None => return Ok(0),
    };

    let mut confirmed_count = 0usize;
    for entry in confs {
        let cid = entry
            .get("id")
            .and_then(|v| {
                v.as_str()
                    .map(|s| s.to_string())
                    .or_else(|| v.as_u64().map(|n| n.to_string()))
            })
            .unwrap_or_default();
        let ck = entry
            .get("nonce")
            .and_then(|v| {
                v.as_str()
                    .map(|s| s.to_string())
                    .or_else(|| v.as_u64().map(|n| n.to_string()))
            })
            .unwrap_or_default();
        let creator_id = entry
            .get("creator_id")
            .and_then(|v| {
                v.as_str()
                    .map(|s| s.to_string())
                    .or_else(|| v.as_u64().map(|n| n.to_string()))
            })
            .unwrap_or_default();
        let conf_type = entry.get("type").and_then(|v| v.as_u64()).unwrap_or(0);

        if cid.is_empty() || ck.is_empty() {
            continue;
        }
        if let Some(target_id) = target_creator_id {
            if !creator_id.is_empty() && creator_id != target_id {
                continue;
            }
        } else if conf_type != 3 && conf_type != 0 {
            // For bulk market sell auto-confirm, focus on market listing confirmations (type 3)
            continue;
        }

        let op_time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let allow_key = generate_confirmation_key(&secret_bytes, op_time, "allow")?;
        let op_url = format!(
            "https://steamcommunity.com/mobileconf/ajaxop?op=allow&p={}&a={}&k={}&t={}&m=react&tag=allow&cid={}&ck={}",
            crate::data::urlencoding_encode(&device_id),
            steam_id,
            crate::data::urlencoding_encode(&allow_key),
            op_time,
            crate::data::urlencoding_encode(&cid),
            crate::data::urlencoding_encode(&ck)
        );

        if let Ok(op_resp) = client
            .get(&op_url)
            .header("Cookie", &cookie_header)
            .send()
            .await
        {
            if let Ok(op_json) = op_resp.json::<serde_json::Value>().await {
                if op_json
                    .get("success")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    confirmed_count += 1;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    Ok(confirmed_count)
}

/// Tests HTTP/SOCKS5 proxy reachability and latency (`ms` + external IP).
pub async fn test_proxy_connection(proxy_url: Option<String>) -> Result<(u128, String), String> {
    let client = if let Some(ref raw) = proxy_url
        .as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        let proxy = reqwest::Proxy::all(*raw).map_err(|e| format!("Invalid proxy URL: {}", e))?;
        crate::http_client::builder()
            .proxy(proxy)
            .timeout(Duration::from_secs(8))
            .build()
            .map_err(|e| format!("Client error: {}", e))?
    } else {
        crate::http_client::builder()
            .timeout(Duration::from_secs(8))
            .build()
            .map_err(|e| format!("Client error: {}", e))?
    };

    let start = Instant::now();
    let resp = client
        .get("https://api.ipify.org")
        .send()
        .await
        .map_err(|e| format!("Connection failed: {}", e))?;
    let latency_ms = start.elapsed().as_millis();
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let ip = resp
        .text()
        .await
        .unwrap_or_else(|_| "OK".to_string())
        .trim()
        .to_string();
    Ok((latency_ms, ip))
}

/// Picks primary proxy if reachable (or only primary configured), otherwise falls back to `backup` proxy.
pub async fn pick_working_proxy(primary: Option<String>, backup: Option<String>) -> Option<String> {
    let p_clean = primary
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let b_clean = backup
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    match (p_clean, b_clean) {
        (Some(p), Some(b)) => {
            if test_proxy_connection(Some(p.clone())).await.is_ok() {
                Some(p)
            } else if test_proxy_connection(Some(b.clone())).await.is_ok() {
                logger::log_warn(&format!(
                    "âš ï¸ Primary proxy failed health check; switched to backup proxy ({})",
                    b
                ));
                Some(b)
            } else {
                Some(p)
            }
        }
        (Some(p), None) => Some(p),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

static PROXY_FAIL_MAP: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();

pub fn mark_proxy_failed(proxy: &str) {
    let clean = proxy.trim();
    if clean.is_empty() {
        return;
    }
    let map = PROXY_FAIL_MAP.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut g) = map.lock() {
        g.insert(clean.to_string(), Instant::now());
    }
}

pub fn is_proxy_cooling_down(proxy: &str) -> bool {
    let clean = proxy.trim();
    if clean.is_empty() {
        return false;
    }
    let map = PROXY_FAIL_MAP.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(g) = map.lock() {
        if let Some(t) = g.get(clean) {
            return t.elapsed() < Duration::from_secs(180);
        }
    }
    false
}

/// Resolves best available proxy using account primary -> backup -> global Proxy Pool (skipping failed proxies).
pub fn pick_effective_proxy(
    primary: Option<&str>,
    backup: Option<&str>,
    settings: &crate::data::AppSettings,
) -> Option<String> {
    let mut candidates: Vec<String> = Vec::new();
    if let Some(p) = primary.map(str::trim).filter(|s| !s.is_empty()) {
        candidates.push(p.to_string());
    }
    if let Some(b) = backup.map(str::trim).filter(|s| !s.is_empty()) {
        if !candidates.iter().any(|x| x == b) {
            candidates.push(b.to_string());
        }
    }
    if settings.proxy_failover_enabled {
        for p in &settings.proxy_pool {
            let clean = p.trim();
            if !clean.is_empty() && !candidates.iter().any(|x| x == clean) {
                candidates.push(clean.to_string());
            }
        }
    }
    for c in &candidates {
        if !is_proxy_cooling_down(c) {
            return Some(c.clone());
        }
    }
    candidates.into_iter().next()
}

pub async fn test_proxy_pool(pool: Vec<String>) -> Vec<(String, Result<(u128, String), String>)> {
    let mut results = Vec::new();
    for raw in pool {
        let p = raw.trim().to_string();
        if p.is_empty() {
            continue;
        }
        let res = test_proxy_connection(Some(p.clone())).await;
        if res.is_err() {
            mark_proxy_failed(&p);
        }
        results.push((p, res));
    }
    results
}

#[derive(Debug, Clone)]
pub struct IncomingGiftOffer {
    pub offer_id: String,
    pub partner_account_id: u64,
    pub receive_count: usize,
    pub give_count: usize,
}

async fn accept_trade_offer_http(
    client: &reqwest::Client,
    session_id: &str,
    cookie_header: &str,
    offer_id: &str,
    partner_account_id: u64,
) -> Result<(), String> {
    let accept_url = format!("https://steamcommunity.com/tradeoffer/{}/accept", offer_id);
    let referer = format!("https://steamcommunity.com/tradeoffer/{}/", offer_id);
    let partner_sid = if partner_account_id > 76561197960265728 {
        partner_account_id
    } else {
        76561197960265728 + partner_account_id
    };
    let body = format!(
        "sessionid={}&serverid=1&tradeofferid={}&partner={}&captcha=",
        crate::data::urlencoding_encode(session_id),
        crate::data::urlencoding_encode(offer_id),
        partner_sid
    );
    let resp = client
        .post(&accept_url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
        )
        .header("Referer", &referer)
        .header("Origin", "https://steamcommunity.com")
        .header("Cookie", cookie_header)
        .header(
            "Content-Type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .body(body)
        .send()
        .await
        .map_err(|e| format!("Network error accepting offer {}: {}", offer_id, e))?;

    let status = resp.status().as_u16();
    let txt = resp.text().await.unwrap_or_default();
    if status != 200 {
        return Err(format!(
            "HTTP {} accepting offer {}: {}",
            status, offer_id, txt
        ));
    }
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(&txt) {
        if let Some(err) = json
            .get("strError")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            return Err(format!("Offer {} rejected: {}", offer_id, err));
        }
    }
    Ok(())
}

/// Checks incoming Steam trade offers and safely auto-accepts ONLY free/gift offers (`give_count == 0 && receive_count > 0`).
pub async fn fetch_and_accept_gift_offers(
    username: &str,
    refresh_token: Option<String>,
    proxy_url: Option<String>,
    api_key: Option<String>,
) -> Result<(usize, usize), String> {
    let tok = refresh_token
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "No saved Steam web token (QR login required)".to_string())?;

    let (session_id, steam_login_secure) =
        get_steam_web_session(&tok, proxy_url.as_deref()).await?;
    let steam_id = extract_steam_id_from_cookie(&steam_login_secure)
        .ok_or_else(|| "Could not resolve SteamID from web cookie".to_string())?;
    let cookie_header = format!(
        "sessionid={}; steamLoginSecure={};",
        session_id, steam_login_secure
    );
    let client = build_http_client(proxy_url.clone());

    let mut gift_offers: Vec<IncomingGiftOffer> = Vec::new();
    let mut total_incoming = 0usize;

    let clean_key = api_key
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty());
    if let Some(ref key) = clean_key {
        let api_url = format!(
            "https://api.steampowered.com/IEconService/GetTradeOffers/v1/?key={}&get_received_offers=1&active_only=1",
            crate::data::urlencoding_encode(key)
        );
        if let Ok(resp) = client.get(&api_url).send().await {
            if let Ok(json) = resp.json::<serde_json::Value>().await {
                if let Some(arr) = json
                    .get("response")
                    .and_then(|r| r.get("trade_offers_received"))
                    .and_then(|a| a.as_array())
                {
                    for off in arr {
                        let state = off
                            .get("trade_offer_state")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        if state != 2 {
                            continue;
                        }
                        total_incoming += 1;
                        let give_cnt = off
                            .get("items_to_give")
                            .and_then(|a| a.as_array())
                            .map(|a| a.len())
                            .unwrap_or(0);
                        let recv_cnt = off
                            .get("items_to_receive")
                            .and_then(|a| a.as_array())
                            .map(|a| a.len())
                            .unwrap_or(0);
                        let oid = off
                            .get("tradeofferid")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let partner = off
                            .get("accountid_other")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        if !oid.is_empty() && give_cnt == 0 && recv_cnt > 0 {
                            gift_offers.push(IncomingGiftOffer {
                                offer_id: oid,
                                partner_account_id: partner,
                                receive_count: recv_cnt,
                                give_count: 0,
                            });
                        }
                    }
                }
            }
        }
    } else {
        // Fallback: parse incoming tradeoffers page with authenticated session cookies
        let page_url = format!(
            "https://steamcommunity.com/profiles/{}/tradeoffers/?l=english",
            steam_id
        );
        let html = client
            .get(&page_url)
            .header("Cookie", &cookie_header)
            .send()
            .await
            .map_err(|e| format!("Tradeoffers page error: {}", e))?
            .text()
            .await
            .unwrap_or_default();
        for block in html.split("id=\"tradeofferid_").skip(1) {
            let oid = block.split('"').next().unwrap_or("").trim().to_string();
            if oid.is_empty() || !oid.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let section = block.split("id=\"tradeofferid_").next().unwrap_or(block);
            let sub = &section[..section.len().min(9000)];
            // Primary section = items we give ("Your offerings"); Secondary = items they offer ("Items you receive")
            let primary_part = sub
                .split("tradeoffer_items primary")
                .nth(1)
                .and_then(|s| s.split("tradeoffer_items_rule").next())
                .unwrap_or("");
            let secondary_part = sub
                .split("tradeoffer_items secondary")
                .nth(1)
                .and_then(|s| s.split("tradeoffer_offer_footer").next())
                .unwrap_or("");
            let give_cnt = primary_part.matches("data-economy-item=").count();
            let recv_cnt = secondary_part.matches("data-economy-item=").count();
            total_incoming += 1;
            let partner = sub
                .split("ShowTradeOffer( '")
                .nth(1)
                .and_then(|s| s.split(',').nth(1))
                .and_then(|p| {
                    p.trim()
                        .trim_matches(|c: char| !c.is_ascii_digit())
                        .parse::<u64>()
                        .ok()
                })
                .unwrap_or(0);
            if give_cnt == 0 && recv_cnt > 0 {
                gift_offers.push(IncomingGiftOffer {
                    offer_id: oid,
                    partner_account_id: partner,
                    receive_count: recv_cnt,
                    give_count: 0,
                });
            }
        }
    }

    let mut accepted = 0usize;
    for g in gift_offers {
        if g.give_count != 0 || g.receive_count == 0 {
            continue;
        }
        match accept_trade_offer_http(
            &client,
            &session_id,
            &cookie_header,
            &g.offer_id,
            g.partner_account_id,
        )
        .await
        {
            Ok(()) => {
                accepted += 1;
                logger::log_success(&format!(
                    "ğŸ [Auto-Accept] Accepted gift offer #{} on {} (+{} item(s), 0 given)",
                    g.offer_id, username, g.receive_count
                ));
            }
            Err(e) => {
                logger::log_warn(&format!("âš ï¸ [Auto-Accept] {}", e));
            }
        }
        tokio::time::sleep(Duration::from_millis(650)).await;
    }

    if accepted > 0 {
        invalidate_inventory_cache(steam_id);
        let msg = format!(
            "ğŸ Auto-Accept ({}): Accepted {} free gift offer(s).",
            username, accepted
        );
        if crate::data::get_global_settings().telegram_enabled {
            crate::telegram::send_telegram_alert(&msg);
        }
    }

    Ok((accepted, total_incoming))
}

#[derive(Debug, Clone)]
pub struct ActiveMarketListing {
    pub listing_id: String,
    pub asset_id: String,
    pub app_id: u32,
    pub context_id: String,
    pub name: String,
    pub market_hash_name: String,
    pub listed_price_usd: f64,
    pub market_lowest_usd: Option<f64>,
}

/// Extracts active sell listings from Steam's server-rendered
/// `/market/activelistings` page. Steam's old `mylistings/render` JSON
/// endpoint now answers HTTP 429 to non-browser clients even after long idle
/// periods, so the SSR payload is the reliable source.
fn parse_active_listings_from_ssr(html: &str) -> Result<Vec<ActiveMarketListing>, String> {
    const SSR_MARKER: &str = "id=\"valve-ssr-data\"";
    let tag_start = html.find(SSR_MARKER).ok_or_else(|| {
        "Steam activelistings: SSR data not found (page layout may have changed).".to_string()
    })?;
    let body_start = html[tag_start..]
        .find('>')
        .map(|i| tag_start + i + 1)
        .ok_or_else(|| "Steam activelistings: malformed SSR script tag.".to_string())?;
    let body_end = html[body_start..]
        .find("</script>")
        .map(|i| body_start + i)
        .ok_or_else(|| "Steam activelistings: unterminated SSR script tag.".to_string())?;

    let ssr: serde_json::Value = serde_json::from_str(&html[body_start..body_end])
        .map_err(|e| format!("Steam activelistings: invalid SSR JSON: {}", e))?;
    let query_data_str = ssr
        .get("renderContext")
        .and_then(|r| r.get("queryData"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Steam activelistings: renderContext.queryData missing.".to_string())?;
    let query_data: serde_json::Value = serde_json::from_str(query_data_str)
        .map_err(|e| format!("Steam activelistings: invalid query data: {}", e))?;

    let mut out = Vec::new();
    let queries = query_data
        .get("queries")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Steam activelistings: listings queries missing.".to_string())?;

    for query in queries {
        let is_active = query
            .get("queryKey")
            .and_then(|v| v.as_array())
            .map(|key| {
                key.first().and_then(|v| v.as_str()) == Some("listings")
                    && key
                        .get(1)
                        .and_then(|v| v.get("category"))
                        .and_then(|v| v.as_str())
                        == Some("active")
            })
            .unwrap_or(false);
        if !is_active {
            continue;
        }

        let pages = query
            .get("state")
            .and_then(|s| s.get("data"))
            .and_then(|d| d.get("pages"))
            .and_then(|p| p.as_array());
        let Some(pages) = pages else { continue };

        for page in pages {
            let listings = page.get("listings").and_then(|l| l.as_array());
            let Some(listings) = listings else { continue };

            for entry in listings {
                let listing = entry.get("listing");
                let description = entry.get("description");

                let listing_id = listing
                    .and_then(|l| l.get("listingid"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if listing_id.is_empty() {
                    continue;
                }

                let asset = listing.and_then(|l| l.get("asset"));
                let asset_id = asset
                    .and_then(|a| a.get("id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let app_id = description
                    .and_then(|d| d.get("appid"))
                    .and_then(|v| v.as_u64())
                    .or_else(|| asset.and_then(|a| a.get("appid")).and_then(|v| v.as_u64()))
                    .unwrap_or(0) as u32;
                if app_id == 0 {
                    continue;
                }
                let context_id = asset
                    .and_then(|a| a.get("contextid"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("6")
                    .to_string();
                let mut name = description
                    .and_then(|d| d.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let market_hash_name = description
                    .and_then(|d| d.get("market_hash_name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if name.is_empty() {
                    name = market_hash_name.clone();
                }

                let cents = |key: &str| -> u64 {
                    listing
                        .and_then(|l| l.get(key))
                        .and_then(|v| {
                            v.as_str()
                                .and_then(|s| s.parse::<u64>().ok())
                                .or_else(|| v.as_u64())
                        })
                        .unwrap_or(0)
                };
                let currency_id = listing
                    .and_then(|l| l.get("currencyid"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let (price_cents, fee_cents) = if currency_id == "2001" {
                    (cents("price"), cents("fee"))
                } else {
                    let converted = (cents("converted_price"), cents("converted_fee"));
                    if converted.0 + converted.1 > 0 {
                        converted
                    } else {
                        (cents("price"), cents("fee"))
                    }
                };
                let mut listed_price_usd = (price_cents + fee_cents) as f64 / 100.0;

                let market_lowest_usd =
                    get_cached_item_price(app_id, &market_hash_name).map(|(p, _)| p);
                if listed_price_usd <= 0.0 {
                    if let Some((cached_price, _)) =
                        get_cached_item_price(app_id, &market_hash_name)
                    {
                        listed_price_usd = cached_price;
                    }
                }

                out.push(ActiveMarketListing {
                    listing_id,
                    asset_id,
                    app_id,
                    context_id,
                    name,
                    market_hash_name,
                    listed_price_usd,
                    market_lowest_usd,
                });
            }
        }
    }

    Ok(out)
}

/// Fetches active Steam Community Market sell listings for the authenticated account.
pub async fn fetch_my_market_listings(
    refresh_token: Option<String>,
    proxy_url: Option<String>,
) -> Result<Vec<ActiveMarketListing>, String> {
    let tok = refresh_token
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "QR / Steam session token required for My Listings.".to_string())?;

    // Clear any stale progress from a previous (possibly interrupted) run.
    set_listing_price_progress(None);

    let (session_id, steam_login_secure) =
        get_steam_web_session(&tok, proxy_url.as_deref()).await?;
    let cookie = format!(
        "sessionid={}; steamLoginSecure={};",
        session_id, steam_login_secure
    );
    let client = build_http_client(proxy_url.clone());

    // Steam's old `/market/mylistings/render/` AJAX endpoint now returns 429
    // to non-browser clients even after hours of idle time. The server-rendered
    // activelistings page carries the same data and is not blocked.
    let url = "https://steamcommunity.com/market/activelistings?count=100";
    // The listings page itself goes through the same shared market gate, so a
    // listings refresh can never run parallel to an inventory price batch.
    if let Some(remaining) = price_rate_limit_remaining() {
        let mins = (remaining.as_secs() + 59) / 60;
        return Err(format!(
            "Steam Market rate limit is still active (~{} min). No request was sent.",
            mins
        ));
    }
    pace_market_request(Duration::from_millis(3500)).await;
    let resp = client
        .get(url)
        .header("Cookie", &cookie)
        .header("Referer", "https://steamcommunity.com/market/")
        .send()
        .await
        .map_err(|e| format!("Network error fetching active listings: {}", e))?;

    if !resp.status().is_success() {
        let status = resp.status();
        if status.as_u16() == 429 {
            mark_price_rate_limited(Duration::from_secs(600));
            logger::log_warn(
                "â³ Steam Market 429 on activelistings â€” pausing market requests for 10 minutes.",
            );
            return Err(
                "Steam Market rate limit (429). Requests paused for 10 minutes.".to_string(),
            );
        }
        return Err(format!("Steam Market activelistings HTTP {}", status));
    }

    let html = resp
        .text()
        .await
        .map_err(|e| format!("Invalid activelistings response: {}", e))?;
    let mut out = parse_active_listings_from_ssr(&html)?;

    // Fetch live market prices for unique listed items if not yet cached.
    // Strictly one-by-one through the same global 3.5s gate used by the
    // inventory prices, reusing the account's web-session cookie and a single
    // keep-alive client. A 429 stops the whole loop instead of retrying.
    let unique_needed: Vec<(u32, String)> = out
        .iter()
        .filter(|l| {
            (l.listed_price_usd == 0.0 || l.market_lowest_usd.is_none())
                && !l.market_hash_name.is_empty()
        })
        .map(|l| (l.app_id, l.market_hash_name.clone()))
        .collect::<std::collections::HashSet<_>>()
        .into_iter()
        .collect();
    let total = unique_needed.len();
    let mut priced = 0usize;
    let mut aborted_by_limit = false;

    if total > 0 {
        if let Some(remaining) = price_rate_limit_remaining() {
            let mins = (remaining.as_secs() + 59) / 60;
            logger::log_warn(&format!(
                "â³ Skipping {} listing price request(s): Steam rate limit still active (~{} min).",
                total, mins
            ));
        } else {
            set_listing_price_progress(Some((0, total)));
            // Short break after the mylistings page request so Steam sees a
            // calm sequence instead of back-to-back requests.
            pace_market_cooldown(Duration::from_secs(2)).await;

            for (idx, (aid, mhn)) in unique_needed.into_iter().enumerate() {
                match fetch_market_price_with_client(&client, &mhn, aid, Some(cookie.as_str()))
                    .await
                {
                    Some((live_p, _)) => {
                        priced += 1;
                        for item in &mut out {
                            if item.app_id == aid && item.market_hash_name == mhn {
                                if item.listed_price_usd == 0.0 {
                                    item.listed_price_usd = live_p;
                                }
                                item.market_lowest_usd = Some(live_p);
                            }
                        }
                    }
                    None => {
                        if price_rate_limit_remaining().is_some() {
                            aborted_by_limit = true;
                            set_listing_price_progress(Some((idx + 1, total)));
                            break;
                        }
                    }
                }
                set_listing_price_progress(Some((idx + 1, total)));
            }
            set_listing_price_progress(None);

            if aborted_by_limit {
                let mins = market_rate_limit_minutes_remaining().unwrap_or(10);
                logger::log_warn(&format!(
                    "â›” Steam 429 during mylistings: priced {}/{} item(s). Market requests paused for ~{} min.",
                    priced, total, mins
                ));
            } else if priced > 0 {
                logger::log_success(&format!(
                    "ğŸ’² Loaded live prices for {}/{} listed item(s).",
                    priced, total
                ));
            }
        }
    }

    Ok(out)
}

/// Cancels an active Steam Market listing (`removelisting`).
pub async fn cancel_market_listing(
    listing_id: &str,
    refresh_token: Option<String>,
    proxy_url: Option<String>,
) -> Result<(), String> {
    let tok = refresh_token
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "QR / Steam session token required.".to_string())?;
    let (session_id, steam_login_secure) =
        get_steam_web_session(&tok, proxy_url.as_deref()).await?;
    let cookie = format!(
        "sessionid={}; steamLoginSecure={};",
        session_id, steam_login_secure
    );
    let client = build_http_client(proxy_url);

    let url = format!(
        "https://steamcommunity.com/market/removelisting/{}",
        listing_id
    );
    let body = format!("sessionid={}", crate::data::urlencoding_encode(&session_id));
    let resp = client
        .post(&url)
        .header("Cookie", &cookie)
        .header("Referer", "https://steamcommunity.com/market/")
        .header("Origin", "https://steamcommunity.com")
        .header(
            "Content-Type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .body(body)
        .send()
        .await
        .map_err(|e| format!("Network error removing listing {}: {}", listing_id, e))?;

    if !resp.status().is_success() {
        return Err(format!(
            "HTTP {} removing listing {}",
            resp.status(),
            listing_id
        ));
    }
    logger::log_info(&format!(
        "ğŸ—‘ Cancelled Steam Market listing #{}",
        listing_id
    ));
    Ok(())
}

/// Cancels active listings that have been undercut above live market lowest price and re-lists them at `(lowest - 0.01)`.
pub async fn auto_reprice_undercut_listings(
    refresh_token: Option<String>,
    steam_id: u64,
    proxy_url: Option<String>,
    settings: &crate::data::AppSettings,
) -> Result<(usize, usize), String> {
    let tok = refresh_token
        .clone()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "QR / Steam session token required.".to_string())?;

    let listings = fetch_my_market_listings(Some(tok.clone()), proxy_url.clone()).await?;
    let scanned = listings.len();
    let (session_id, steam_login_secure) =
        get_steam_web_session(&tok, proxy_url.as_deref()).await?;
    let cookie = format!(
        "sessionid={}; steamLoginSecure={};",
        session_id, steam_login_secure
    );
    let client = build_http_client(proxy_url.clone());

    let mut repriced = 0usize;
    for l in listings {
        if l.listed_price_usd <= 0.03 {
            continue;
        }
        let dummy = InventoryItem {
            asset_id: l.asset_id.clone(),
            name: l.name.clone(),
            market_hash_name: l.market_hash_name.clone(),
            app_id: l.app_id,
            marketable: true,
            tradable: true,
            ..Default::default()
        };
        if crate::trade_rules::is_item_locked(&dummy, settings) {
            continue;
        }
        let live_lowest = match l.market_lowest_usd {
            Some(p) => Some(p),
            None => fetch_market_price(&l.market_hash_name, l.app_id, proxy_url.clone())
                .await
                .map(|(p, _)| p),
        };
        let Some(lowest) = live_lowest else { continue };
        // Reprice only when our listing is meaningfully higher than current lowest listing
        if l.listed_price_usd <= lowest + 0.015 {
            continue;
        }
        let new_gross = (lowest - 0.01).max(0.03);
        let new_net = calculate_seller_receives(new_gross);
        let seller_cents = ((new_net * 100.0).round().max(1.0)) as u64;

        let rm_url = format!(
            "https://steamcommunity.com/market/removelisting/{}",
            l.listing_id
        );
        let rm_body = format!("sessionid={}", crate::data::urlencoding_encode(&session_id));
        let rm_ok = client
            .post(&rm_url)
            .header("Cookie", &cookie)
            .header("Referer", "https://steamcommunity.com/market/")
            .header("Origin", "https://steamcommunity.com")
            .header(
                "Content-Type",
                "application/x-www-form-urlencoded; charset=UTF-8",
            )
            .body(rm_body)
            .send()
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false);
        if !rm_ok {
            continue;
        }

        tokio::time::sleep(Duration::from_millis(2100)).await;

        let form = format!(
            "sessionid={}&appid={}&contextid={}&assetid={}&amount=1&price={}",
            crate::data::urlencoding_encode(&session_id),
            l.app_id,
            crate::data::urlencoding_encode(&l.context_id),
            crate::data::urlencoding_encode(&l.asset_id),
            seller_cents
        );
        let referer = format!(
            "https://steamcommunity.com/profiles/{}/inventory/",
            steam_id
        );
        if let Ok(sell_resp) = client
            .post("https://steamcommunity.com/market/sellitem/")
            .header("Cookie", &cookie)
            .header("Referer", &referer)
            .header("Origin", "https://steamcommunity.com")
            .header(
                "Content-Type",
                "application/x-www-form-urlencoded; charset=UTF-8",
            )
            .body(form)
            .send()
            .await
        {
            if sell_resp.status().is_success() {
                if let Ok(sj) = sell_resp.json::<serde_json::Value>().await {
                    if sj.get("success").and_then(|v| v.as_bool()).unwrap_or(false) {
                        repriced += 1;
                        logger::log_success(&format!(
                            "âš¡ [Auto-Reprice] {} repriced ${:.2} -> ${:.2}",
                            l.name, l.listed_price_usd, new_gross
                        ));
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(2400)).await;
    }

    invalidate_inventory_cache(steam_id);
    Ok((repriced, scanned))
}

/// Sends outgoing friend requests from all QR-authenticated alt accounts to `main_steam_id`
/// and automatically accepts them on the Main account via `AddFriendAjax`.
pub async fn auto_friend_alts_and_main(
    main_steam_id: u64,
    main_username: String,
    main_token: Option<String>,
    main_proxy: Option<String>,
    alts: Vec<(String, u64, Option<String>, Option<String>)>,
) -> Result<(usize, usize), String> {
    if main_steam_id == 0 {
        return Err("Target Main account has invalid SteamID.".to_string());
    }
    let m_tok = main_token
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            format!(
                "Target Main account '{}' requires QR login token.",
                main_username
            )
        })?;

    let (main_sid, main_sls) = get_steam_web_session(&m_tok, main_proxy.as_deref()).await?;
    let main_cookie = format!("sessionid={}; steamLoginSecure={};", main_sid, main_sls);
    let main_client = build_http_client(main_proxy);

    let mut attempted = 0usize;
    let mut connected = 0usize;

    for (alt_user, alt_steam_id, alt_tok_opt, alt_proxy) in alts {
        if alt_steam_id == 0 || alt_steam_id == main_steam_id {
            continue;
        }
        let Some(alt_tok) = alt_tok_opt
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        attempted += 1;
        if let Ok((a_sid, a_sls)) = get_steam_web_session(&alt_tok, alt_proxy.as_deref()).await {
            let a_cookie = format!("sessionid={}; steamLoginSecure={};", a_sid, a_sls);
            let a_client = build_http_client(alt_proxy);
            let add_body = format!(
                "sessionID={}&steamid={}&accept_invite=0",
                crate::data::urlencoding_encode(&a_sid),
                main_steam_id
            );
            let _ = a_client
                .post("https://steamcommunity.com/actions/AddFriendAjax")
                .header("Cookie", &a_cookie)
                .header(
                    "Referer",
                    &format!("https://steamcommunity.com/profiles/{}", main_steam_id),
                )
                .header("Origin", "https://steamcommunity.com")
                .header(
                    "Content-Type",
                    "application/x-www-form-urlencoded; charset=UTF-8",
                )
                .body(add_body)
                .send()
                .await;

            tokio::time::sleep(Duration::from_millis(900)).await;

            let accept_body = format!(
                "sessionID={}&steamid={}&accept_invite=1",
                crate::data::urlencoding_encode(&main_sid),
                alt_steam_id
            );
            if let Ok(acc_resp) = main_client
                .post("https://steamcommunity.com/actions/AddFriendAjax")
                .header("Cookie", &main_cookie)
                .header(
                    "Referer",
                    &format!(
                        "https://steamcommunity.com/profiles/{}/friends/pending",
                        main_steam_id
                    ),
                )
                .header("Origin", "https://steamcommunity.com")
                .header(
                    "Content-Type",
                    "application/x-www-form-urlencoded; charset=UTF-8",
                )
                .body(accept_body)
                .send()
                .await
            {
                if acc_resp.status().is_success() {
                    connected += 1;
                    logger::log_success(&format!(
                        "ğŸ¤ [Auto-Friend] Connected {} <-> {}",
                        alt_user, main_username
                    ));
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(1400)).await;
    }

    Ok((connected, attempted))
}

static AUTO_SELL_DAILY: OnceLock<Mutex<(String, u32)>> = OnceLock::new();

pub fn remaining_auto_sell_quota(daily_limit: u32) -> u32 {
    if daily_limit == 0 {
        return u32::MAX;
    }
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let lock = AUTO_SELL_DAILY.get_or_init(|| Mutex::new((today.clone(), 0)));
    if let Ok(mut g) = lock.lock() {
        if g.0 != today {
            *g = (today, 0);
        }
        daily_limit.saturating_sub(g.1)
    } else {
        daily_limit
    }
}

pub fn record_auto_sell_sold(count: u32) {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let lock = AUTO_SELL_DAILY.get_or_init(|| Mutex::new((today.clone(), 0)));
    if let Ok(mut g) = lock.lock() {
        if g.0 != today {
            *g = (today, count);
        } else {
            g.1 = g.1.saturating_add(count);
        }
    }
}

/// Evaluates cached inventory items against Smart Auto-Sell filters (`cards_only`, `duplicates_only`,
/// `game_filter`, `auto_sell_threshold`, and remaining `daily_limit`).
pub fn filter_auto_sell_candidates(
    items: &[InventoryItem],
    settings: &crate::data::AppSettings,
    remaining_quota: u32,
) -> Vec<InventoryItem> {
    if remaining_quota == 0 {
        return Vec::new();
    }
    let filters: Vec<String> = settings
        .auto_sell_game_filter
        .split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    let mut counts_by_hash: HashMap<String, usize> = HashMap::new();
    if settings.auto_sell_duplicates_only {
        for it in items.iter().filter(|i| i.marketable) {
            *counts_by_hash
                .entry(it.market_hash_name.clone())
                .or_insert(0) += (it.amount.max(1)) as usize;
        }
    }

    let mut kept_one: HashMap<String, bool> = HashMap::new();
    let mut out = Vec::new();
    for it in items {
        if !it.marketable {
            continue;
        }
        if crate::trade_rules::is_item_locked(it, settings)
            || (settings.whitelist_enabled
                && !crate::trade_rules::is_item_whitelisted(it, settings))
        {
            continue;
        }
        let price = match it.market_price {
            Some(p) if p > 0.005 && p <= settings.auto_sell_threshold => p,
            _ => continue,
        };
        let _ = price;
        if settings.auto_sell_cards_only {
            let t = it.item_type.to_lowercase();
            if !t.contains("card") && !t.contains("kart") && !t.contains("ĞºĞ°Ñ€Ñ‚Ğ¾Ñ‡")
            {
                continue;
            }
        }
        if !filters.is_empty() {
            let g_low = it.game_name.to_lowercase();
            let app_s = it.app_id.to_string();
            if !filters.iter().any(|f| g_low.contains(f) || app_s == *f) {
                continue;
            }
        }
        if settings.auto_sell_duplicates_only {
            let total_copies = counts_by_hash
                .get(&it.market_hash_name)
                .copied()
                .unwrap_or(0);
            if total_copies <= 1 {
                continue;
            }
            if !kept_one.contains_key(&it.market_hash_name) {
                kept_one.insert(it.market_hash_name.clone(), true);
                if it.amount <= 1 {
                    continue;
                }
            }
        }
        out.push(it.clone());
        if out.len() >= remaining_quota as usize {
            break;
        }
    }
    out
}

pub fn find_auto_sell_candidates(
    steam_id: u64,
    settings: &crate::data::AppSettings,
) -> Vec<InventoryItem> {
    let items = get_cached_detailed_inventory(steam_id);
    let quota = remaining_auto_sell_quota(settings.auto_sell_daily_limit);
    filter_auto_sell_candidates(&items, settings, quota)
}

pub async fn run_smart_auto_sell_for_account(
    refresh_token: Option<String>,
    steam_id: u64,
    proxy_url: Option<String>,
    identity_secret: Option<String>,
    settings: &crate::data::AppSettings,
) -> BulkSellResult {
    let candidates = find_auto_sell_candidates(steam_id, settings);
    if candidates.is_empty() {
        return BulkSellResult {
            total_sold: 0,
            total_gross: 0.0,
            total_net: 0.0,
            requires_mobile_confirmation: false,
            mobile_confirmation_count: 0,
            error_count: 0,
            error_message: Some("No matching items under active Auto-Sell rules.".to_string()),
            sold_asset_ids: Vec::new(),
        };
    }
    let res = execute_bulk_sell(
        &candidates,
        settings.sell_strategy,
        settings.sell_custom_offset,
        refresh_token,
        steam_id,
        proxy_url,
        identity_secret,
    )
    .await;
    if res.total_sold > 0 {
        record_auto_sell_sold(res.total_sold as u32);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_steam_id_from_cookie() {
        assert_eq!(
            extract_steam_id_from_cookie("76561198012345678%7C%7CeyJhbGci"),
            Some(76561198012345678)
        );
        assert_eq!(
            extract_steam_id_from_cookie("76561198012345678||eyJhbGci"),
            Some(76561198012345678)
        );
        assert_eq!(extract_steam_id_from_cookie("invalid"), None);
    }

    #[test]
    fn test_device_id_and_conf_key() {
        let did = derive_device_id(76561198012345678);
        assert!(did.starts_with("android:"));
        assert_eq!(did.len(), 8 + 36);
        let key = generate_confirmation_key(b"test_secret_bytes", 1_700_000_000, "conf").unwrap();
        assert!(!key.is_empty());
    }

    #[test]
    fn test_smart_auto_sell_filters() {
        let mut settings = crate::data::AppSettings::default();
        settings.auto_sell_threshold = 0.20;
        settings.auto_sell_cards_only = true;
        settings.auto_sell_duplicates_only = true;
        settings.auto_sell_game_filter = "cs2, 730, Portal".to_string();

        let make =
            |id: &str, hash: &str, typ: &str, game: &str, app_id: u32, price: f64| InventoryItem {
                asset_id: id.into(),
                market_hash_name: hash.into(),
                item_type: typ.into(),
                game_name: game.into(),
                app_id,
                amount: 1,
                marketable: true,
                market_price: Some(price),
                ..Default::default()
            };
        let items = vec![
            make("1", "CardA", "Trading Card", "Portal 2", 620, 0.08),
            make("2", "CardA", "Trading Card", "Portal 2", 620, 0.08), // duplicate kept 1 -> sold 1
            make("3", "CardB", "Trading Card", "Portal 2", 620, 0.08), // unique -> skipped by duplicates_only
            make("4", "Crate", "Container", "CS2", 730, 0.10), // non-card -> skipped by cards_only
            make("5", "Expensive", "Trading Card", "Portal 2", 620, 0.90), // > threshold
        ];
        let matched = filter_auto_sell_candidates(&items, &settings, 10);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].asset_id, "2");
    }

    #[test]
    fn test_parse_usd_price_formats() {
        assert_eq!(parse_usd_price("$0.09"), Some(0.09));
        assert_eq!(parse_usd_price("$1,234.56"), Some(1234.56));
        assert_eq!(parse_usd_price("0,14 USD"), Some(0.14));
        assert_eq!(parse_usd_price("--"), None);
    }

    #[test]
    fn test_seller_receives_matches_steam_fees() {
        // Buyer price -> seller share with 1c Steam + 1c publisher minimums.
        assert_eq!(calculate_seller_receives(0.03), 0.01);
        assert_eq!(calculate_seller_receives(0.04), 0.02);
        assert_eq!(calculate_seller_receives(0.05), 0.03);
        assert_eq!(calculate_seller_receives(0.06), 0.04);
        assert_eq!(calculate_seller_receives(0.10), 0.08);
        // 15% total fees apply once the percentage exceeds the 1c minimums.
        assert_eq!(calculate_seller_receives(1.15), 1.00);
    }

    #[test]
    fn test_parse_active_listings_from_ssr() {
        let query_data = serde_json::json!({
            "queries": [{
                "queryKey": ["listings", { "category": "active" }],
                "state": { "data": { "pages": [{
                    "listings": [{
                        "listing": {
                            "listingid": "123456789",
                            "asset": { "id": "987654321", "appid": 753, "contextid": "6" },
                            "price": "4",
                            "fee": "2",
                            "currencyid": "2001"
                        },
                        "description": {
                            "appid": 753,
                            "name": "Tarhana",
                            "market_hash_name": "1392060-:tarhana:"
                        }
                    }]
                }]}}
            }]
        });
        let ssr = serde_json::json!({
            "renderContext": { "queryData": query_data.to_string() }
        });
        let html = format!(
            "<html><script type=\"application/json\" id=\"valve-ssr-data\">{}</script></html>",
            ssr
        );

        let listings = parse_active_listings_from_ssr(&html).expect("parse SSR listings");
        assert_eq!(listings.len(), 1);
        let l = &listings[0];
        assert_eq!(l.listing_id, "123456789");
        assert_eq!(l.asset_id, "987654321");
        assert_eq!(l.app_id, 753);
        assert_eq!(l.context_id, "6");
        assert_eq!(l.market_hash_name, "1392060-:tarhana:");
        assert!((l.listed_price_usd - 0.06).abs() < 0.001);
    }
}
