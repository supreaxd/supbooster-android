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
}

#[derive(Default, Clone, Copy)]
pub(crate) struct BusyState {
    pub drops: bool,
    pub items: bool,
    pub games: bool,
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
