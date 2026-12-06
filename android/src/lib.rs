#![allow(non_snake_case)]

use supbooster_core::data::{ActiveDropGame, AppSettings};

#[cfg(target_os = "android")]
use std::sync::atomic::{AtomicU32, Ordering};

#[cfg(target_os = "android")]
mod notify;
#[cfg(target_os = "android")]
mod remote;
#[cfg(target_os = "android")]
mod remote_client;
#[cfg(target_os = "android")]
mod service;
mod ui;

#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct ServiceController {
    app: winit::platform::android::activity::AndroidApp,
}

#[cfg(target_os = "android")]
impl ServiceController {
    fn new(app: winit::platform::android::activity::AndroidApp) -> Self {
        Self { app }
    }

    fn call(&self, method: &str) -> Result<(), String> {
        use jni::objects::{JClass, JObject};
        use jni::JavaVM;

        let vm = unsafe { JavaVM::from_raw(self.app.vm_as_ptr() as *mut jni::sys::JavaVM) }
            .map_err(|error| format!("JavaVM: {error}"))?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|error| format!("JNIEnv: {error}"))?;
        let activity =
            unsafe { JObject::from_raw(self.app.activity_as_ptr() as jni::sys::jobject) };

        // Resolve the app class through the activity's own class loader; a bare
        // FindClass from the NativeActivity thread is not guaranteed to see
        // application classes.
        let loader = env
            .call_method(
                &activity,
                "getClassLoader",
                "()Ljava/lang/ClassLoader;",
                &[],
            )
            .and_then(|value| value.l())
            .map_err(|error| format!("getClassLoader: {error}"))?;
        let class_name = env
            .new_string("com.supreaxd.supbooster.MainActivity")
            .map_err(|error| format!("class name: {error}"))?;
        let class = env
            .call_method(
                &loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[(&class_name).into()],
            )
            .and_then(|value| value.l())
            .map_err(|error| format!("loadClass: {error}"))?;
        let class = JClass::from(class);

        env.call_static_method(
            &class,
            method,
            "(Landroid/content/Context;)V",
            &[(&activity).into()],
        )
        .map(|_| ())
        .map_err(|error| format!("{method}: {error}"))
    }

    fn start(&self) -> Result<(), String> {
        self.call("startBooster")
    }

    fn stop(&self) -> Result<(), String> {
        self.call("stopBooster")
    }

    fn import_config(&self) -> Result<(), String> {
        self.call("importConfig")
    }

    fn battery_settings(&self) -> Result<(), String> {
        self.call("openBatterySettings")
    }

    fn export_config(&self) -> Result<(), String> {
        self.call("exportConfig")
    }

    /// Opens a SAF save dialog with generated text (CSV / log export).
    fn export_text(&self, filename: &str, content: &str) -> Result<(), String> {
        use jni::objects::{JClass, JObject, JValue};
        use jni::JavaVM;

        let vm = unsafe { JavaVM::from_raw(self.app.vm_as_ptr() as *mut jni::sys::JavaVM) }
            .map_err(|error| format!("JavaVM: {error}"))?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|error| format!("JNIEnv: {error}"))?;
        let activity =
            unsafe { JObject::from_raw(self.app.activity_as_ptr() as jni::sys::jobject) };
        let loader = env
            .call_method(
                &activity,
                "getClassLoader",
                "()Ljava/lang/ClassLoader;",
                &[],
            )
            .and_then(|value| value.l())
            .map_err(|error| format!("getClassLoader: {error}"))?;
        let class_name = env
            .new_string("com.supreaxd.supbooster.MainActivity")
            .map_err(|error| format!("class name: {error}"))?;
        let class = env
            .call_method(
                &loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[(&class_name).into()],
            )
            .and_then(|value| value.l())
            .map_err(|error| format!("loadClass: {error}"))?;
        let class = JClass::from(class);
        let j_filename = env
            .new_string(filename)
            .map_err(|error| format!("filename: {error}"))?;
        let j_content = env
            .new_string(content)
            .map_err(|error| format!("content: {error}"))?;
        env.call_static_method(
            &class,
            "exportText",
            "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)V",
            &[
                JValue::Object(&activity),
                JValue::Object(&j_filename),
                JValue::Object(&j_content),
            ],
        )
        .map(|_| ())
        .map_err(|error| format!("exportText: {error}"))
    }

    /// `Some(true)` means Android still restricts the app in the background.
    pub(crate) fn battery_optimized(&self) -> Option<bool> {
        use jni::objects::{JClass, JObject};
        use jni::JavaVM;

        let vm = unsafe { JavaVM::from_raw(self.app.vm_as_ptr() as *mut jni::sys::JavaVM) }.ok()?;
        let mut env = vm.attach_current_thread().ok()?;
        let activity =
            unsafe { JObject::from_raw(self.app.activity_as_ptr() as jni::sys::jobject) };
        let loader = env
            .call_method(
                &activity,
                "getClassLoader",
                "()Ljava/lang/ClassLoader;",
                &[],
            )
            .ok()?
            .l()
            .ok()?;
        let class_name = env
            .new_string("com.supreaxd.supbooster.MainActivity")
            .ok()?;
        let class = env
            .call_method(
                &loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[(&class_name).into()],
            )
            .ok()?
            .l()
            .ok()?;
        let class = JClass::from(class);
        env.call_static_method(
            &class,
            "isBatteryOptimized",
            "(Landroid/content/Context;)Z",
            &[(&activity).into()],
        )
        .ok()?
        .z()
        .ok()
    }
}

#[cfg(not(target_os = "android"))]
#[derive(Clone)]
pub struct ServiceController;

#[cfg(not(target_os = "android"))]
impl ServiceController {
    fn start(&self) -> Result<(), String> {
        Err("Android only".to_string())
    }

    fn stop(&self) -> Result<(), String> {
        Err("Android only".to_string())
    }

    fn import_config(&self) -> Result<(), String> {
        Err("Android only".to_string())
    }

    fn battery_settings(&self) -> Result<(), String> {
        Err("Android only".to_string())
    }

    fn export_config(&self) -> Result<(), String> {
        Err("Android only".to_string())
    }

    fn export_text(&self, _filename: &str, _content: &str) -> Result<(), String> {
        Err("Android only".to_string())
    }

    pub(crate) fn battery_optimized(&self) -> Option<bool> {
        None
    }
}

pub(crate) struct AccountRow {
    pub id: u64,
    pub steam_id: u64,
    pub username: String,
    pub status: String,
    pub hours_boosted: f64,
    pub total_items: Option<usize>,
    pub card_count: Option<usize>,
    pub cs2_items: Option<usize>,
    pub tf2_items: Option<usize>,
    pub last_checked: Option<String>,
    pub vac_banned: bool,
    pub trade_banned: bool,
    pub limited_account: bool,
    pub health_last_checked: Option<String>,
    pub avatar_url: Option<String>,
    pub persona_name: Option<String>,
    pub total_cards_earned: u64,
    pub total_items_sold: u64,
    pub total_gross_earned: f64,
    pub total_net_earned: f64,
    pub has_2fa: bool,
    pub has_identity_secret: bool,
}

/// Everything the account detail page needs. The editable fields are copied
/// into a local draft by the UI, so worker updates never overwrite an edit in
/// progress.
pub(crate) struct AccountDetail {
    pub steam_id: u64,
    pub username: String,
    pub status: String,
    pub hours_boosted: f64,
    pub custom_title: String,
    pub persona_state: supbooster_core::data::PersonaState,
    pub games: Vec<supbooster_core::data::GameEntry>,
    pub owned_games: Vec<supbooster_core::data::GameEntry>,
    pub proxy: String,
    pub backup_proxy: String,
    pub preset_enabled: bool,
    pub preset_games: Vec<supbooster_core::data::GameEntry>,
    pub preset_start_hour: u8,
    pub preset_end_hour: u8,
    pub vac_banned: bool,
    pub trade_banned: bool,
    pub limited_account: bool,
    pub health_last_checked: Option<String>,
    pub refresh_token_present: bool,
    pub identity_secret_present: bool,
    pub shared_secret_present: bool,
    pub afk_reply_custom: String,
    pub shared_secret: String,
    pub identity_secret: String,
    pub persona_name: String,
    pub avatar_url: Option<String>,
    pub total_cards_earned: u64,
    pub total_items_sold: u64,
    pub total_gross_earned: f64,
    pub total_net_earned: f64,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct BusyState {
    pub drops: bool,
    pub items: bool,
    pub games: bool,
}

pub(crate) struct MarketListing {
    pub listing_id: String,
    pub name: String,
    pub price: f64,
    pub lowest: Option<f64>,
}

pub(crate) struct TradeResultRow {
    pub source: String,
    pub target: String,
    pub item_count: usize,
    pub status: String,
    pub message: String,
}

pub(crate) fn service_status() -> String {
    #[cfg(target_os = "android")]
    {
        service::status()
    }
    #[cfg(not(target_os = "android"))]
    {
        "masaüstü önizleme".to_string()
    }
}

pub(crate) fn account_views() -> Vec<AccountRow> {
    #[cfg(target_os = "android")]
    {
        service::account_views()
            .into_iter()
            .map(|account| AccountRow {
                id: account.id,
                steam_id: account.steam_id,
                username: account.username,
                status: account.status,
                hours_boosted: account.hours_boosted,
                total_items: account.total_items,
                card_count: account.card_count,
                cs2_items: account.cs2_items,
                tf2_items: account.tf2_items,
                last_checked: account.last_checked,
                vac_banned: account.vac_banned,
                trade_banned: account.trade_banned,
                limited_account: account.limited_account,
                health_last_checked: account.health_last_checked,
                avatar_url: account.avatar_url,
                persona_name: account.persona_name,
                total_cards_earned: account.total_cards_earned,
                total_items_sold: account.total_items_sold,
                total_gross_earned: account.total_gross_earned,
                total_net_earned: account.total_net_earned,
                has_2fa: account.has_2fa,
                has_identity_secret: account.has_identity_secret,
            })
            .collect()
    }
    #[cfg(not(target_os = "android"))]
    {
        Vec::new()
    }
}

pub(crate) fn account_detail(id: u64) -> Option<AccountDetail> {
    #[cfg(target_os = "android")]
    {
        service::account_detail(id)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = id;
        None
    }
}

pub(crate) fn save_account_presence(
    id: u64,
    custom_title: String,
    persona_state: supbooster_core::data::PersonaState,
    games: Vec<supbooster_core::data::GameEntry>,
) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::save_account_presence(id, custom_title, persona_state, games)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (id, custom_title, persona_state, games);
        Err("Android only".to_string())
    }
}

pub(crate) fn add_account(
    username: &str,
    password: &str,
    shared_secret: Option<String>,
    custom_title: Option<String>,
) -> Result<u64, String> {
    #[cfg(target_os = "android")]
    {
        service::add_account(username, password, shared_secret, custom_title)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (username, password, shared_secret, custom_title);
        Err("Android only".to_string())
    }
}

pub(crate) fn add_account_with_token(username: &str, refresh_token: &str) -> Result<u64, String> {
    #[cfg(target_os = "android")]
    {
        service::add_account_with_token(username, refresh_token)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (username, refresh_token);
        Err("Android only".to_string())
    }
}

pub(crate) fn delete_account(id: u64) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::delete_account(id)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = id;
        Err("Android only".to_string())
    }
}

pub(crate) fn start_account(id: u64) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::start_account(id)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = id;
        Err("Android only".to_string())
    }
}

pub(crate) fn stop_account(id: u64) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::stop_account(id)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = id;
        Err("Android only".to_string())
    }
}

pub(crate) fn restart_account(id: u64) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::restart_account(id)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = id;
        Err("Android only".to_string())
    }
}

pub(crate) fn submit_guard(id: u64, code: &str) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::submit_guard(id, code)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (id, code);
        Err("Android only".to_string())
    }
}

pub(crate) fn add_game_to_account(id: u64, app_id: u32, name: &str) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::add_game_to_account(id, app_id, name)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (id, app_id, name);
        Err("Android only".to_string())
    }
}

#[allow(dead_code)]
pub(crate) fn remove_game_from_account(id: u64, app_id: u32) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::remove_game_from_account(id, app_id)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (id, app_id);
        Err("Android only".to_string())
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn save_account_extra(
    id: u64,
    proxy: Option<String>,
    backup_proxy: Option<String>,
    preset_enabled: bool,
    preset_games: Vec<supbooster_core::data::GameEntry>,
    preset_start_hour: u8,
    preset_end_hour: u8,
) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::save_account_extra(
            id,
            proxy,
            backup_proxy,
            preset_enabled,
            preset_games,
            preset_start_hour,
            preset_end_hour,
        )
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (
            id,
            proxy,
            backup_proxy,
            preset_enabled,
            preset_games,
            preset_start_hour,
            preset_end_hour,
        );
        Err("Android only".to_string())
    }
}

pub(crate) fn refresh_account_health(id: u64) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::refresh_account_health(id)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = id;
        Err("Android only".to_string())
    }
}

/// Sends a Telegram test message with the currently saved settings.
pub(crate) fn send_telegram_test() {
    #[cfg(target_os = "android")]
    {
        service::send_telegram_test();
    }
}

/// Posts a local device notification so the permission/channel can be checked.
pub(crate) fn test_notification() {
    #[cfg(target_os = "android")]
    {
        crate::notify::post(
            "info",
            "SupBoost",
            "Test bildirimi / Test notification",
        );
    }
}

/// The most recent log lines shown in the Settings > Logs card.
pub(crate) fn log_lines(limit: usize) -> Vec<(String, String)> {
    #[cfg(target_os = "android")]
    {
        service::log_lines(limit)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = limit;
        Vec::new()
    }
}

/// Loads the account's active Steam Market listings in the background.
pub(crate) fn load_market_listings(id: u64) {
    #[cfg(target_os = "android")]
    {
        service::load_market_listings(id);
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = id;
    }
}

/// Returns `(listings, message, busy)`.
pub(crate) fn market_listings() -> (Vec<MarketListing>, Option<String>, bool) {
    #[cfg(target_os = "android")]
    {
        let (listings, message, busy) = service::market_listings();
        (
            listings
                .into_iter()
                .map(|listing| MarketListing {
                    listing_id: listing.listing_id,
                    name: listing.name,
                    price: listing.price,
                    lowest: listing.lowest,
                })
                .collect(),
            message,
            busy,
        )
    }
    #[cfg(not(target_os = "android"))]
    {
        (Vec::new(), None, false)
    }
}

pub(crate) fn cancel_market_listing(id: u64, listing_id: String) {
    #[cfg(target_os = "android")]
    {
        service::cancel_market_listing(id, listing_id);
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (id, listing_id);
    }
}

pub(crate) fn sell_duplicate_cards(id: u64) -> Result<usize, String> {
    #[cfg(target_os = "android")]
    {
        service::sell_duplicate_cards(id)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = id;
        Err("Android only".to_string())
    }
}

pub(crate) fn price_history(market_hash_name: &str) -> Option<(Vec<f64>, Option<f64>)> {
    #[cfg(target_os = "android")]
    {
        service::price_history(market_hash_name)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = market_hash_name;
        None
    }
}

pub(crate) fn save_account_credentials(
    id: u64,
    shared_secret: Option<String>,
    identity_secret: Option<String>,
    afk_reply: String,
) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::save_account_credentials(id, shared_secret, identity_secret, afk_reply)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (id, shared_secret, identity_secret, afk_reply);
        Err("Android only".to_string())
    }
}

pub(crate) fn run_consolidate(
    target_id: u64,
    source_ids: Vec<u64>,
    cards_only: bool,
) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::run_consolidate(target_id, source_ids, cards_only)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (target_id, source_ids, cards_only);
        Err("Android only".to_string())
    }
}

/// Returns `(results, busy)`.
pub(crate) fn trade_results() -> (Vec<TradeResultRow>, bool) {
    #[cfg(target_os = "android")]
    {
        let (rows, busy) = service::trade_results();
        (
            rows.into_iter()
                .map(|row| TradeResultRow {
                    source: row.source,
                    target: row.target,
                    item_count: row.item_count,
                    status: row.status,
                    message: row.message,
                })
                .collect(),
            busy,
        )
    }
    #[cfg(not(target_os = "android"))]
    {
        (Vec::new(), false)
    }
}

pub(crate) fn trade_history() -> Vec<supbooster_core::data::TradeHistoryEntry> {
    #[cfg(target_os = "android")]
    {
        service::trade_history()
    }
    #[cfg(not(target_os = "android"))]
    {
        Vec::new()
    }
}

pub(crate) fn clear_trade_history() {
    #[cfg(target_os = "android")]
    service::clear_trade_history();
}

pub(crate) fn accept_gifts(id: u64) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::accept_gifts(id)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = id;
        Err("Android only".to_string())
    }
}

pub(crate) fn friend_alts(id: u64) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::friend_alts(id)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = id;
        Err("Android only".to_string())
    }
}

pub(crate) fn reprice_listings(id: u64) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::reprice_listings(id)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = id;
        Err("Android only".to_string())
    }
}

pub(crate) fn smart_auto_sell(id: u64) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::smart_auto_sell(id)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = id;
        Err("Android only".to_string())
    }
}

pub(crate) fn sell_selected(
    id: u64,
    asset_ids: Vec<String>,
    strategy: supbooster_core::data::SellStrategy,
    custom_offset: f64,
) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::sell_selected(id, asset_ids, strategy, custom_offset)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (id, asset_ids, strategy, custom_offset);
        Err("Android only".to_string())
    }
}

pub(crate) fn claim_free_games() {
    #[cfg(target_os = "android")]
    service::claim_free_games();
}

pub(crate) fn complete_discovery(id: u64) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        service::complete_discovery(id)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = id;
        Err("Android only".to_string())
    }
}

pub(crate) fn action_message() -> String {
    #[cfg(target_os = "android")]
    {
        service::action_message()
    }
    #[cfg(not(target_os = "android"))]
    {
        String::new()
    }
}

pub(crate) fn card_drops_csv() -> String {
    #[cfg(target_os = "android")]
    {
        service::card_drops_csv()
    }
    #[cfg(not(target_os = "android"))]
    {
        String::new()
    }
}

pub(crate) fn accounts_csv() -> String {
    #[cfg(target_os = "android")]
    {
        service::accounts_csv()
    }
    #[cfg(not(target_os = "android"))]
    {
        String::new()
    }
}

pub(crate) fn request_trade_url(id: u64) {
    #[cfg(target_os = "android")]
    service::request_trade_url(id);
    #[cfg(not(target_os = "android"))]
    {
        let _ = id;
    }
}

pub(crate) fn take_trade_url_result() -> Option<(bool, String)> {
    #[cfg(target_os = "android")]
    {
        service::take_trade_url_result()
    }
    #[cfg(not(target_os = "android"))]
    {
        None
    }
}

pub(crate) fn reset_account_stats() {
    #[cfg(target_os = "android")]
    service::reset_account_stats();
}

pub(crate) fn refresh_owned_games(id: u64) {
    #[cfg(target_os = "android")]
    {
        service::refresh_owned_games(id);
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = id;
    }
}

pub(crate) fn refresh_account_inventory(id: u64) {
    #[cfg(target_os = "android")]
    {
        service::refresh_account_inventory(id);
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = id;
    }
}

pub(crate) fn inventory_items(steam_id: u64) -> Vec<supbooster_core::data::InventoryItem> {
    if steam_id == 0 {
        return Vec::new();
    }
    supbooster_core::inventory::get_cached_detailed_inventory(steam_id)
}

pub(crate) fn active_drops(steam_id: u64) -> Vec<ActiveDropGame> {
    if steam_id == 0 {
        return Vec::new();
    }
    supbooster_core::inventory::get_cached_active_drops(steam_id)
}

pub(crate) fn config_message() -> String {
    #[cfg(target_os = "android")]
    {
        service::config_message()
    }
    #[cfg(not(target_os = "android"))]
    {
        String::new()
    }
}

pub(crate) fn load_settings() -> AppSettings {
    #[cfg(target_os = "android")]
    {
        service::ui_settings()
    }
    #[cfg(not(target_os = "android"))]
    {
        AppSettings::default()
    }
}

pub(crate) fn save_settings(settings: &AppSettings) {
    #[cfg(target_os = "android")]
    {
        if let Err(error) = service::save_ui_settings(settings) {
            log::warn!("Could not save UI settings: {error}");
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = settings;
    }
}

pub(crate) fn restart_worker() {
    #[cfg(target_os = "android")]
    service::restart();
}

pub(crate) fn refresh_inventory() {
    #[cfg(target_os = "android")]
    service::refresh_inventories();
}

pub(crate) fn scan_active_drops() {
    #[cfg(target_os = "android")]
    service::scan_active_drops();
}

pub(crate) fn busy_state() -> BusyState {
    #[cfg(target_os = "android")]
    {
        let (inventory, drops) = service::busy();
        let _ = inventory;
        BusyState {
            drops,
            items: service::busy_items(),
            games: service::busy_games(),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        BusyState::default()
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    service::init_logger();
    log::info!("SupBoost Android app starting");

    if let Some(path) = app.internal_data_path() {
        service::init_paths(path.to_string_lossy().to_string());
    }

    let controller = ServiceController::new(app.clone());
    let mut options = eframe::NativeOptions::default();
    options.event_loop_builder = Some(Box::new(move |builder| {
        use winit::platform::android::EventLoopBuilderExtAndroid;
        builder.with_android_app(app);
    }));

    eframe::run_native(
        "SupBoost",
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, Some(controller))))),
    )
    .unwrap();
}

#[cfg(target_os = "android")]
static STATUS_BAR_DP: AtomicU32 = AtomicU32::new(0);

/// Height of the Android status bar in dp, pushed from `MainActivity` during
/// `onCreate`. Reading it from Java on the UI thread avoids a JNI round trip on
/// the render thread, which delayed the first frame on cold start.
pub(crate) fn status_bar_inset_dp() -> f32 {
    #[cfg(target_os = "android")]
    {
        let value = f32::from_bits(STATUS_BAR_DP.load(Ordering::Relaxed));
        if value.is_finite() && value > 0.0 {
            value
        } else {
            28.0
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        0.0
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_supreaxd_supbooster_MainActivity_nativeStatusBarHeight(
    _env: jni::JNIEnv,
    _class: jni::objects::JClass,
    dp: jni::sys::jfloat,
) {
    let value = dp as f32;
    if value.is_finite() && value > 0.0 && value < 120.0 {
        STATUS_BAR_DP.store(value.to_bits(), Ordering::Relaxed);
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_supreaxd_supbooster_MainActivity_nativePersistHours(
    _env: jni::JNIEnv,
    _class: jni::objects::JClass,
) {
    crate::service::persist_hours();
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_supreaxd_supbooster_BoosterService_nativeStart(
    mut env: jni::JNIEnv,
    class: jni::objects::JClass,
    files_dir: jni::objects::JString,
) {
    crate::notify::init(&mut env, &class);
    let dir = env
        .get_string(&files_dir)
        .map(|value| value.into())
        .unwrap_or_default();
    service::start(dir);
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_supreaxd_supbooster_BoosterService_nativeStop(
    _env: jni::JNIEnv,
    _class: jni::objects::JClass,
) {
    service::stop();
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_supreaxd_supbooster_BoosterService_nativeStatus(
    env: jni::JNIEnv,
    _class: jni::objects::JClass,
) -> jni::sys::jstring {
    env.new_string(service::status())
        .map(|value| value.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_supreaxd_supbooster_BoosterService_nativeReload(
    mut env: jni::JNIEnv,
    _class: jni::objects::JClass,
    files_dir: jni::objects::JString,
) {
    let dir = env
        .get_string(&files_dir)
        .map(|value| value.into())
        .unwrap_or_default();
    service::reload(dir);
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_supreaxd_supbooster_BoosterService_nativeImportResult(
    mut env: jni::JNIEnv,
    _class: jni::objects::JClass,
    success: jni::sys::jboolean,
    message: jni::objects::JString,
) {
    let message: String = env
        .get_string(&message)
        .map(|value| value.into())
        .unwrap_or_default();
    let prefix = if success == jni::sys::JNI_TRUE {
        "OK"
    } else {
        "ERROR"
    };
    service::set_config_message(format!("{prefix}: {message}"));
}
