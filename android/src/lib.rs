#![allow(non_snake_case)]

use supbooster_core::data::{ActiveDropGame, AppSettings};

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
#[no_mangle]
pub extern "system" fn Java_com_supreaxd_supbooster_BoosterService_nativeStart(
    mut env: jni::JNIEnv,
    _class: jni::objects::JClass,
    files_dir: jni::objects::JString,
) {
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
        "HATA"
    };
    service::set_config_message(format!("{prefix}: {message}"));
}
