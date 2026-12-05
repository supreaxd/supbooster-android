use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use supbooster_core::data::{
    Account, AccountStatus, AppConfig, AppSettings, GameEntry, PersonaState,
};
use supbooster_core::{discord, logger, paths, steam, telegram};

static RUNNING: AtomicBool = AtomicBool::new(false);
static ACCOUNTS: OnceLock<Mutex<Vec<Arc<Mutex<Account>>>>> = OnceLock::new();
static CONFIG_MESSAGE: OnceLock<Mutex<String>> = OnceLock::new();
static FILES_DIR: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static UI_SETTINGS: OnceLock<Mutex<Option<AppSettings>>> = OnceLock::new();
static BUSY_INVENTORY: AtomicBool = AtomicBool::new(false);
static BUSY_DROPS: AtomicBool = AtomicBool::new(false);
static BUSY_ITEMS: AtomicBool = AtomicBool::new(false);
static BUSY_GAMES: AtomicBool = AtomicBool::new(false);
static CONFIG_WRITE: OnceLock<Mutex<()>> = OnceLock::new();

fn config_write_lock() -> &'static Mutex<()> {
    CONFIG_WRITE.get_or_init(|| Mutex::new(()))
}

fn accounts() -> &'static Mutex<Vec<Arc<Mutex<Account>>>> {
    ACCOUNTS.get_or_init(|| Mutex::new(Vec::new()))
}

fn files_dir_cell() -> &'static Mutex<Option<String>> {
    FILES_DIR.get_or_init(|| Mutex::new(None))
}

fn ui_settings_cell() -> &'static Mutex<Option<AppSettings>> {
    UI_SETTINGS.get_or_init(|| Mutex::new(None))
}

/// Initialises storage for the UI before the foreground service is started.
/// The service calls the same function with the same directory.
pub fn init_paths(files_dir: String) {
    paths::init(PathBuf::from(&files_dir));
    if let Ok(mut cell) = files_dir_cell().lock() {
        *cell = Some(files_dir);
    }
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
    init_paths(files_dir.clone());
    supbooster_core::inventory::init_inventory_cache_from_disk();

    if RUNNING.swap(true, Ordering::SeqCst) {
        log::info!("native worker already running");
        return;
    }

    logger::log_info(&format!(
        "SupBoost Android worker starting (files_dir={files_dir})"
    ));

    let config = AppConfig::load();
    if let Ok(mut cell) = ui_settings_cell().lock() {
        *cell = Some(config.settings.clone());
    }

    // Credentials pushed for the first run are plaintext. Re-encrypt them with
    // the app-local key, then remove the pre-encryption `.bak` copy that
    // `AppConfig::save` creates. Skip the rewrite when everything is already
    // encrypted so the UI can read the config without racing a startup write.
    let plain = |value: &str| !value.is_empty() && !value.starts_with("enc:v1:");
    let needs_encryption = config.accounts.iter().any(|account| {
        plain(&account.password)
            || account.refresh_token.as_deref().map(plain).unwrap_or(false)
            || account.shared_secret.as_deref().map(plain).unwrap_or(false)
            || account
                .identity_secret
                .as_deref()
                .map(plain)
                .unwrap_or(false)
    });
    if needs_encryption {
        config.save();
    }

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

/// Returns the persisted settings for the dashboard. Loads them on first use.
pub fn ui_settings() -> AppSettings {
    if let Some(settings) = ui_settings_cell().lock().ok().and_then(|cell| cell.clone()) {
        return settings;
    }

    // The service may be re-writing the config on first start. Wait briefly for
    // a complete JSON document instead of caching defaults from a partial file.
    for attempt in 0..6 {
        if config_is_readable() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50 * (attempt + 1)));
    }

    let settings = AppConfig::load().settings;
    if let Ok(mut cell) = ui_settings_cell().lock() {
        *cell = Some(settings.clone());
    }
    settings
}

fn config_is_readable() -> bool {
    let path = AppConfig::config_path();
    match std::fs::read_to_string(&path) {
        Ok(content) => {
            let trimmed = content.trim();
            trimmed.starts_with('{') && trimmed.ends_with('}')
        }
        Err(_) => true,
    }
}

/// Persists dashboard settings without touching the in-memory account state.
pub fn save_ui_settings(settings: &AppSettings) -> Result<(), String> {
    let _guard = config_write_lock().lock().unwrap();
    let mut config = AppConfig::load();
    config.settings = settings.clone();
    config.save();

    #[cfg(target_os = "android")]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(
            AppConfig::config_path(),
            std::fs::Permissions::from_mode(0o600),
        );
    }
    let _ = std::fs::remove_file(AppConfig::config_path().with_extension("bak"));

    if let Ok(mut cell) = ui_settings_cell().lock() {
        *cell = Some(settings.clone());
    }
    Ok(())
}

/// Stops and starts the worker with the same files directory.
pub fn restart() {
    let dir = files_dir_cell().lock().ok().and_then(|cell| cell.clone());
    match dir {
        Some(dir) => reload(dir),
        None => logger::log_warn("Restart requested before the paths were initialised"),
    }
}

/// Busy flags shown by the dashboard for the manual refresh buttons.
pub fn busy() -> (bool, bool) {
    (
        BUSY_INVENTORY.load(Ordering::SeqCst),
        BUSY_DROPS.load(Ordering::SeqCst),
    )
}

/// Re-checks every account inventory in the background.
pub fn refresh_inventories() {
    if BUSY_INVENTORY.swap(true, Ordering::SeqCst) {
        return;
    }

    let runtime_accounts = accounts().lock().unwrap().clone();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        if let Ok(runtime) = runtime {
            runtime.block_on(async {
                for account in runtime_accounts {
                    let (username, steam_id, proxy) = {
                        let account = account.lock().unwrap();
                        (
                            account.username.clone(),
                            account.steam_id,
                            account.proxy.clone(),
                        )
                    };
                    if steam_id == 0 {
                        continue;
                    }
                    let _ = supbooster_core::inventory::check_inventory_tracker(
                        username, steam_id, proxy,
                    )
                    .await;
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                }
            });
        }
        BUSY_INVENTORY.store(false, Ordering::SeqCst);
    });
}

/// Scans the card-drop queue for every account in the background.
pub fn scan_active_drops() {
    if BUSY_DROPS.swap(true, Ordering::SeqCst) {
        return;
    }

    let runtime_accounts = accounts().lock().unwrap().clone();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        if let Ok(runtime) = runtime {
            runtime.block_on(async {
                for account in runtime_accounts {
                    let (steam_id, proxy) = {
                        let account = account.lock().unwrap();
                        (account.steam_id, account.proxy.clone())
                    };
                    if steam_id == 0 {
                        continue;
                    }
                    let _ = supbooster_core::inventory::fetch_active_drops(steam_id, proxy).await;
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                }
            });
        }
        BUSY_DROPS.store(false, Ordering::SeqCst);
    });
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
                id: account.id,
                steam_id: account.steam_id,
                username: account.username.clone(),
                status: status_label(&account.status),
                hours_boosted: account.hours_boosted,
                total_items: inventory.as_ref().map(|info| info.total_items),
                card_count: inventory.as_ref().map(|info| info.card_count),
                cs2_items: inventory.as_ref().map(|info| info.cs2_items),
                tf2_items: inventory.as_ref().map(|info| info.tf2_items),
                last_checked: inventory.as_ref().map(|info| info.last_checked.clone()),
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

fn account_arc(id: u64) -> Option<Arc<Mutex<Account>>> {
    let runtime_accounts = accounts().lock().ok()?.clone();
    for account in runtime_accounts {
        let matches = account.lock().map(|a| a.id == id).unwrap_or(false);
        if matches {
            return Some(account);
        }
    }
    None
}

/// Full account snapshot for the account detail page.
pub fn account_detail(id: u64) -> Option<crate::AccountDetail> {
    let account = account_arc(id)?;
    let account = account.lock().ok()?;
    let mut owned_games = account.owned_games.clone();
    if owned_games.is_empty() && account.steam_id > 0 {
        owned_games = supbooster_core::inventory::get_cached_owned_games(account.steam_id);
    }
    Some(crate::AccountDetail {
        steam_id: account.steam_id,
        username: account.username.clone(),
        status: status_label(&account.status),
        hours_boosted: account.hours_boosted,
        custom_title: account.custom_title.clone(),
        persona_state: account.persona_state,
        games: account.games.clone(),
        owned_games,
    })
}

/// Writes the edited presence/game list into the live worker, persists the
/// account and hot-reloads the Steam presence of a running session.
pub fn save_account_presence(
    id: u64,
    custom_title: String,
    persona_state: PersonaState,
    games: Vec<GameEntry>,
) -> Result<(), String> {
    let account = account_arc(id).ok_or_else(|| "account not found".to_string())?;
    let snapshot = {
        let mut live = account
            .lock()
            .map_err(|_| "account lock poisoned".to_string())?;
        live.custom_title = custom_title.clone();
        live.persona_state = persona_state;
        live.games = games.clone();
        live.clone()
    };

    persist_account(snapshot.clone())?;
    steam::update_presence(
        id,
        games,
        custom_title,
        persona_state,
        snapshot.afk_reply_custom,
    );
    logger::log_info(&format!(
        "Saved account settings for {} ({} games)",
        snapshot.username,
        snapshot.games.len()
    ));
    Ok(())
}

/// Persists one runtime account into `booster_config.json` without touching the
/// other accounts or the UI settings already on disk.
fn persist_account(account: Account) -> Result<(), String> {
    let _guard = config_write_lock().lock().unwrap();
    let mut config = AppConfig::load();
    match config.accounts.iter_mut().find(|a| a.id == account.id) {
        Some(slot) => *slot = account,
        None => config.accounts.push(account),
    }
    config.save();

    #[cfg(target_os = "android")]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(
            AppConfig::config_path(),
            std::fs::Permissions::from_mode(0o600),
        );
    }
    let _ = std::fs::remove_file(AppConfig::config_path().with_extension("bak"));
    Ok(())
}

/// Loads the Steam library (badges pages) for one account in the background.
pub fn refresh_owned_games(id: u64) {
    if BUSY_GAMES.swap(true, Ordering::SeqCst) {
        return;
    }

    let Some(account) = account_arc(id) else {
        BUSY_GAMES.store(false, Ordering::SeqCst);
        return;
    };
    let (steam_id, proxy, username) = {
        let account = account.lock().unwrap();
        (
            account.steam_id,
            account.proxy.clone(),
            account.username.clone(),
        )
    };
    if steam_id == 0 {
        BUSY_GAMES.store(false, Ordering::SeqCst);
        return;
    }

    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        if let Ok(runtime) = runtime {
            let games = runtime.block_on(
                supbooster_core::inventory::fetch_account_owned_games_force(steam_id, proxy),
            );
            if !games.is_empty() {
                let snapshot = {
                    let mut live = account.lock().unwrap();
                    live.owned_games = games;
                    live.clone()
                };
                if let Err(error) = persist_account(snapshot) {
                    logger::log_warn(&format!("Could not save the game library: {error}"));
                }
                logger::log_success(&format!(
                    "[{username}] Loaded {} owned games.",
                    snapshot_games(&account)
                ));
            } else {
                logger::log_warn(&format!(
                    "[{username}] Steam returned no owned games (library may be private)."
                ));
            }
        }
        BUSY_GAMES.store(false, Ordering::SeqCst);
    });
}

fn snapshot_games(account: &Arc<Mutex<Account>>) -> usize {
    account
        .lock()
        .map(|account| account.owned_games.len())
        .unwrap_or(0)
}

/// Fetches the detailed Steam inventory (cards, CS2, TF2) plus prices for one
/// account. The item list lands in the cache before the slower price pass.
pub fn refresh_account_inventory(id: u64) {
    if BUSY_ITEMS.swap(true, Ordering::SeqCst) {
        return;
    }

    let Some(account) = account_arc(id) else {
        BUSY_ITEMS.store(false, Ordering::SeqCst);
        return;
    };
    let (username, steam_id, proxy) = {
        let account = account.lock().unwrap();
        (
            account.username.clone(),
            account.steam_id,
            account.proxy.clone(),
        )
    };
    if steam_id == 0 {
        BUSY_ITEMS.store(false, Ordering::SeqCst);
        return;
    }

    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        if let Ok(runtime) = runtime {
            runtime.block_on(async {
                let _ = supbooster_core::inventory::check_inventory_tracker(
                    username.clone(),
                    steam_id,
                    proxy.clone(),
                )
                .await;

                let items = supbooster_core::inventory::fetch_detailed_inventory(
                    steam_id,
                    proxy.clone(),
                )
                .await;
                if items.is_empty() {
                    logger::log_warn(&format!(
                        "[{username}] Detailed inventory is empty (private inventory or rate limit)."
                    ));
                } else {
                    logger::log_success(&format!(
                        "[{username}] Loaded {} detailed inventory items.",
                        items.len()
                    ));
                }

                // The item list is usable now; the price pass runs behind it.
                BUSY_ITEMS.store(false, Ordering::SeqCst);

                // Keep this runtime alive so the paced market-price task spawned
                // by `fetch_detailed_inventory` can finish without being dropped.
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(900);
                while std::time::Instant::now() < deadline {
                    if supbooster_core::inventory::get_price_refresh_progress().is_none() {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
            });
        }
        BUSY_ITEMS.store(false, Ordering::SeqCst);
    });
}

pub fn busy_items() -> bool {
    BUSY_ITEMS.load(Ordering::SeqCst)
}

pub fn busy_games() -> bool {
    BUSY_GAMES.load(Ordering::SeqCst)
}
