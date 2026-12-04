//! Inventory and card-drop stubs for the first Android boosting milestone.
//!
//! The Linux inventory implementation is large and is ported in a later
//! milestone. The worker only needs these entry points to compile and to keep
//! card-drop logging visible.

use crate::data::GameEntry;

#[derive(Clone, Debug)]
pub struct CardDropEvent {
    pub timestamp: String,
    pub username: String,
    pub game_name: String,
    pub card_name: String,
    pub market_price: String,
}

pub fn record_card_drop(event: CardDropEvent) {
    crate::logger::log_info(&format!(
        "[{}] Card dropped: {} in {} ({})",
        event.username, event.card_name, event.game_name, event.market_price
    ));
}

pub fn store_owned_games_cache(_steam_id: u64, _games: Vec<GameEntry>) {}

pub async fn pick_working_proxy(primary: Option<String>, backup: Option<String>) -> Option<String> {
    let primary = primary.filter(|proxy| !proxy.trim().is_empty());
    let backup = backup.filter(|proxy| !proxy.trim().is_empty());
    primary.or(backup)
}

pub async fn check_inventory_tracker(
    _username: String,
    _steam_id: u64,
    _proxy_url: Option<String>,
) {
}

pub async fn trigger_auto_send_to_main(_my_steam_id: u64, _username: String, _all_items: bool) {}

/// The full web-session bootstrap lives in the Linux inventory module. The
/// Android port gets it together with the inventory milestone.
pub async fn get_steam_web_session(
    _refresh_token: &str,
    _proxy_url: Option<&str>,
) -> Result<(String, String), String> {
    Err("Steam web session is not available in this Android build yet".to_string())
}
