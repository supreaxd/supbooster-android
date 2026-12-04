use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use supbooster_core::data::{Account, AccountStatus, AppConfig};
use supbooster_core::{discord, logger, paths, steam, telegram};

static RUNNING: AtomicBool = AtomicBool::new(false);
static ACCOUNTS: OnceLock<Mutex<Vec<Arc<Mutex<Account>>>>> = OnceLock::new();
static CONFIG_MESSAGE: OnceLock<Mutex<String>> = OnceLock::new();

fn accounts() -> &'static Mutex<Vec<Arc<Mutex<Account>>>> {
    ACCOUNTS.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn init_logger() {
    android_logger::init_once(
        android_logger::Config::default()
            .with_tag("SupBoost")
            .with_max_level(log::LevelFilter::Info),
    );
}

pub fn start(files_dir: String) {
    init_logger();
    paths::init(PathBuf::from(&files_dir));

    if RUNNING.swap(true, Ordering::SeqCst) {
        log::info!("native worker already running");
        return;
    }

    logger::log_info(&format!(
        "SupBoost Android worker starting (files_dir={files_dir})"
    ));

    let config = AppConfig::load();

    // Credentials pushed for the first run are plaintext. Re-encrypt them with
    // the app-local key, then remove the pre-encryption `.bak` copy that
    // `AppConfig::save` creates.
    config.save();
    // The config holds encrypted credentials; keep it private even though the
    // whole directory is already inside the app sandbox.
    #[cfg(target_os = "android")]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(
            AppConfig::config_path(),
            std::fs::Permissions::from_mode(0o600),
        );
    }
    let _ = std::fs::remove_file(AppConfig::config_path().with_extension("bak"));

    discord::init_discord_notifier(
        config.settings.discord_webhook_url.clone(),
        config.settings.discord_notify_cards,
        config.settings.discord_notify_errors,
        config.settings.discord_notify_status,
    );

    let runtime_accounts: Vec<Arc<Mutex<Account>>> = config
        .accounts
        .iter()
        .cloned()
        .map(|account| Arc::new(Mutex::new(account)))
        .collect();
    let account_count = runtime_accounts.len();
    *accounts().lock().unwrap() = runtime_accounts.clone();

    if account_count == 0 {
        logger::log_warn(
            "No accounts configured. Push config/booster_config.json into the app files directory.",
        );
        return;
    }

    logger::log_info(&format!(
        "Starting {account_count} account worker(s) from the Android config"
    ));

    // Give the ported Telegram module the live account list so remote commands
    // and inventory auto-send can resolve accounts. `init_telegram_bot` is a
    // no-op unless `telegram_enabled` is set in the config.
    telegram::register_accounts_for_bot(runtime_accounts.clone());
    telegram::init_telegram_bot();

    for account in &runtime_accounts {
        steam::start_boost(account.clone());
    }
}

pub fn stop() {
    if !RUNNING.swap(false, Ordering::SeqCst) {
        log::info!("native worker already stopped");
        return;
    }

    let runtime_accounts = accounts().lock().unwrap().clone();
    for account in runtime_accounts {
        let id = account.lock().unwrap().id;
        steam::stop_boost(id, account);
    }
    logger::log_info("SupBoost Android worker stopped");
}

/// Reloads the worker after a config import.
pub fn reload(files_dir: String) {
    logger::log_info("Reloading SupBoost configuration after import");
    std::thread::spawn(move || {
        stop();
        std::thread::sleep(std::time::Duration::from_millis(800));
        start(files_dir);
    });
}

/// Sets the message shown by the dashboard after a config import.
pub fn set_config_message(message: String) {
    let cell = CONFIG_MESSAGE.get_or_init(|| Mutex::new(String::new()));
    if let Ok(mut cell) = cell.lock() {
        *cell = message;
    }
}

pub fn config_message() -> String {
    CONFIG_MESSAGE
        .get_or_init(|| Mutex::new(String::new()))
        .lock()
        .map(|cell| cell.clone())
        .unwrap_or_default()
}

pub fn status() -> String {
    if !RUNNING.load(Ordering::SeqCst) {
        return "durduruldu".to_string();
    }

    let runtime_accounts = accounts().lock().unwrap();
    if runtime_accounts.is_empty() {
        return "hesap yok · yapılandırma bekleniyor".to_string();
    }

    let total = runtime_accounts.len();
    let mut boosting = 0usize;
    let mut connecting = 0usize;
    let mut guard = 0usize;
    let mut reconnecting = 0usize;
    let mut paused = 0usize;
    let mut errors = 0usize;

    for account in runtime_accounts.iter() {
        match account.lock().unwrap().status {
            AccountStatus::Boosting => boosting += 1,
            AccountStatus::Connecting => connecting += 1,
            AccountStatus::AwaitingSteamGuard { .. } => guard += 1,
            AccountStatus::Reconnecting { .. } => reconnecting += 1,
            AccountStatus::PausedForGame { .. } => paused += 1,
            AccountStatus::Error(_) => errors += 1,
            AccountStatus::Idle => {}
        }
    }

    let mut parts = vec![format!("{boosting}/{total} boosting")];
    if connecting > 0 {
        parts.push(format!("{connecting} bağlanıyor"));
    }
    if guard > 0 {
        parts.push(format!("{guard} Steam Guard"));
    }
    if reconnecting > 0 {
        parts.push(format!("{reconnecting} yeniden bağlanıyor"));
    }
    if paused > 0 {
        parts.push(format!("{paused} oyunda"));
    }
    if errors > 0 {
        parts.push(format!("{errors} hata"));
    }
    parts.join(" · ")
}

/// A UI-friendly snapshot of one account.
pub struct AccountView {
    pub username: String,
    pub status: String,
    pub hours_boosted: f64,
    pub total_items: Option<usize>,
    pub card_count: Option<usize>,
}

/// Returns a snapshot for the NativeActivity dashboard. The UI and the worker
/// share the process, so the in-memory inventory cache is available here.
pub fn account_views() -> Vec<AccountView> {
    let runtime_accounts = match accounts().lock() {
        Ok(guard) => guard.clone(),
        Err(_) => return Vec::new(),
    };

    runtime_accounts
        .iter()
        .map(|account| {
            let account = account.lock().unwrap();
            let inventory = supbooster_core::inventory::get_account_inventory(account.steam_id);
            AccountView {
                username: account.username.clone(),
                status: status_label(&account.status),
                hours_boosted: account.hours_boosted,
                total_items: inventory.as_ref().map(|info| info.total_items),
                card_count: inventory.as_ref().map(|info| info.card_count),
            }
        })
        .collect()
}

fn status_label(status: &AccountStatus) -> String {
    match status {
        AccountStatus::Idle => "durdu".to_string(),
        AccountStatus::Connecting => "bağlanıyor".to_string(),
        AccountStatus::AwaitingSteamGuard { .. } => "Steam Guard bekleniyor".to_string(),
        AccountStatus::Boosting => "boosting".to_string(),
        AccountStatus::PausedForGame { app_name, .. } => format!("oyunda: {app_name}"),
        AccountStatus::Reconnecting {
            attempt,
            retry_in_secs,
        } => format!("yeniden bağlanıyor ({attempt}, {retry_in_secs}s)"),
        AccountStatus::Error(error) => format!("hata: {error}"),
    }
}
