use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use supbooster_core::data::{
    Account, AccountStatus, AppConfig, AppSettings, GameEntry, PersonaState,
};
use supbooster_core::{account_health, discord, logger, paths, steam, telegram};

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

    // Start (or re-bind) the remote listener before the account early-return:
    // the phone can be managed even with zero accounts configured.
    crate::remote::apply_settings(&config.settings);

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

    // Android can kill the foreground service at any time. Without a periodic
    // write, the in-memory `hours_boosted` counter would reset to the value of
    // the last config save (usually 0) after every restart.
    std::thread::spawn(|| {
        while RUNNING.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_secs(120));
            if RUNNING.load(Ordering::SeqCst) {
                persist_hours();
            }
        }
    });
}

pub fn stop() {
    crate::remote::stop();
    if !RUNNING.swap(false, Ordering::SeqCst) {
        log::info!("native worker already stopped");
        return;
    }

    // Capture the final boost hours before the workers go away.
    persist_hours();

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
    // Keep the core global settings in sync so Telegram, Discord and the
    // worker see the values saved from the phone UI.
    supbooster_core::data::update_global_settings(settings);
    // Apply notification settings immediately. Telegram's initializer is
    // guarded by a running flag, so repeated calls are safe.
    discord::update_discord_notifier(
        settings.discord_webhook_url.clone(),
        settings.discord_notify_cards,
        settings.discord_notify_errors,
        settings.discord_notify_status,
    );
    telegram::init_telegram_bot();
    // Tell connected PCs that the settings snapshot changed and apply any
    // remote enable/port switch made from the phone UI.
    crate::remote::bump_settings_rev();
    crate::remote::apply_settings(settings);
    Ok(())
}

/// Sends a Telegram test message using the saved token and chat id.
pub fn send_telegram_test() {
    let settings = ui_settings();
    if !settings.telegram_enabled
        || settings.telegram_bot_token.trim().is_empty()
        || settings.telegram_chat_id.trim().is_empty()
    {
        logger::log_warn("Telegram test skipped: enable Telegram and fill token/chat id first");
        return;
    }
    supbooster_core::data::update_global_settings(&settings);
    telegram::send_telegram_alert("SupBoost test message ✅\nTelegram notifications are working.");
    logger::log_info("Telegram test message queued");
}

/// Returns the newest log lines as `(level, message)` pairs.
pub fn log_lines(limit: usize) -> Vec<(String, String)> {
    let logs = logger::get_logs();
    let start = logs.len().saturating_sub(limit);
    logs[start..]
        .iter()
        .map(|entry| {
            (
                entry.level.badge().to_string(),
                format!("{} {}", entry.timestamp, entry.message),
            )
        })
        .collect()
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

fn language() -> supbooster_core::i18n::Language {
    ui_settings().language
}

pub fn status() -> String {
    let lang = language();
    let pick = |en: &'static str, tr: &'static str, ru: &'static str| match lang {
        supbooster_core::i18n::Language::Turkish => tr,
        supbooster_core::i18n::Language::Russian => ru,
        _ => en,
    };
    if !RUNNING.load(Ordering::SeqCst) {
        return pick("stopped", "durduruldu", "остановлено").to_string();
    }

    let runtime_accounts = accounts().lock().unwrap();
    if runtime_accounts.is_empty() {
        return pick(
            "no accounts · waiting for configuration",
            "hesap yok · yapılandırma bekleniyor",
            "нет аккаунтов · ожидание настройки",
        )
        .to_string();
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
        parts.push(format!(
            "{connecting} {}",
            pick("connecting", "bağlanıyor", "подключение")
        ));
    }
    if guard > 0 {
        parts.push(format!("{guard} Steam Guard"));
    }
    if reconnecting > 0 {
        parts.push(format!(
            "{reconnecting} {}",
            pick("reconnecting", "yeniden bağlanıyor", "переподключение")
        ));
    }
    if paused > 0 {
        parts.push(format!("{paused} {}", pick("in game", "oyunda", "в игре")));
    }
    if errors > 0 {
        parts.push(format!("{errors} {}", pick("error", "hata", "ошибка")));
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
                vac_banned: account.vac_banned,
                trade_banned: account.trade_banned,
                limited_account: account.limited_account,
                health_last_checked: account.health_last_checked.clone(),
                avatar_url: account.avatar_url.clone(),
                persona_name: account.persona_name.clone(),
                total_cards_earned: account.total_cards_earned,
                total_items_sold: account.total_items_sold,
                total_gross_earned: account.total_gross_earned,
                total_net_earned: account.total_net_earned,
                has_2fa: account
                    .shared_secret
                    .as_deref()
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false)
                    || account
                        .refresh_token
                        .as_deref()
                        .map(|s| !s.trim().is_empty())
                        .unwrap_or(false),
                has_identity_secret: account
                    .identity_secret
                    .as_deref()
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false),
            }
        })
        .collect()
}

fn status_label(status: &AccountStatus) -> String {
    let lang = language();
    let pick = |en: &'static str, tr: &'static str, ru: &'static str| match lang {
        supbooster_core::i18n::Language::Turkish => tr,
        supbooster_core::i18n::Language::Russian => ru,
        _ => en,
    };
    match status {
        AccountStatus::Idle => pick("stopped", "durdu", "остановлен").to_string(),
        AccountStatus::Connecting => pick("connecting", "bağlanıyor", "подключение").to_string(),
        AccountStatus::AwaitingSteamGuard { .. } => pick(
            "Steam Guard required",
            "Steam Guard bekleniyor",
            "Требуется Steam Guard",
        )
        .to_string(),
        AccountStatus::Boosting => pick("boosting", "kasılıyor", "фарм").to_string(),
        AccountStatus::PausedForGame { app_name, .. } => {
            format!("{}: {app_name}", pick("in game", "oyunda", "в игре"))
        }
        AccountStatus::Reconnecting {
            attempt,
            retry_in_secs,
        } => format!(
            "{} ({attempt}, {retry_in_secs}s)",
            pick("reconnecting", "yeniden bağlanıyor", "переподключение")
        ),
        AccountStatus::Error(error) => format!("{}: {error}", pick("error", "hata", "ошибка")),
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
        proxy: account.proxy.clone().unwrap_or_default(),
        backup_proxy: account.backup_proxy.clone().unwrap_or_default(),
        preset_enabled: account.game_preset_enabled,
        preset_games: account.preset_games.clone(),
        preset_start_hour: account.preset_start_hour,
        preset_end_hour: account.preset_end_hour,
        vac_banned: account.vac_banned,
        trade_banned: account.trade_banned,
        limited_account: account.limited_account,
        health_last_checked: account.health_last_checked.clone(),
        refresh_token_present: account
            .refresh_token
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false),
        identity_secret_present: account
            .identity_secret
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false),
        shared_secret_present: account
            .shared_secret
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false),
        afk_reply_custom: account.afk_reply_custom.clone().unwrap_or_default(),
        shared_secret: account.shared_secret.clone().unwrap_or_default(),
        identity_secret: account.identity_secret.clone().unwrap_or_default(),
        persona_name: account.persona_name.clone().unwrap_or_default(),
        avatar_url: account.avatar_url.clone(),
        total_cards_earned: account.total_cards_earned,
        total_items_sold: account.total_items_sold,
        total_gross_earned: account.total_gross_earned,
        total_net_earned: account.total_net_earned,
    })
}

/// Exports accounts for a paired device. Steam session tokens and Guard
/// secrets are included (passwords are never exported) so the receiving
/// device can keep boosting without re-entering credentials.
pub fn accounts_transfer(id: Option<u64>) -> Value {
    let runtime_accounts = match accounts().lock() {
        Ok(guard) => guard.clone(),
        Err(_) => return serde_json::json!({"accounts": [], "transferable": 0, "skipped": 0}),
    };

    let mut exported = Vec::new();
    let mut transferable = 0u64;
    let mut skipped = 0u64;

    for account in runtime_accounts {
        let Ok(account) = account.lock() else {
            continue;
        };
        if let Some(want) = id {
            if account.id != want {
                continue;
            }
        }
        let token = account
            .refresh_token
            .clone()
            .filter(|value| !value.trim().is_empty());
        let has_token = token.is_some();
        if has_token {
            transferable += 1;
        } else {
            skipped += 1;
        }
        exported.push(serde_json::json!({
            "id": account.id,
            "username": account.username,
            "custom_title": account.custom_title,
            "steam_id": account.steam_id,
            "persona_name": account.persona_name,
            "avatar_url": account.avatar_url,
            "refresh_token": token,
            "shared_secret": account.shared_secret,
            "identity_secret": account.identity_secret,
            "proxy": account.proxy,
            "backup_proxy": account.backup_proxy,
            "transferable": has_token,
            "games": account.games.iter().map(|game| serde_json::json!({
                "app_id": game.app_id,
                "name": game.name,
                "target_hours": game.target_hours,
                "boosted_hours": game.boosted_hours,
            })).collect::<Vec<_>>(),
        }));
    }

    serde_json::json!({
        "accounts": exported,
        "transferable": transferable,
        "skipped": skipped,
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

/// Merges live boost hours into the on-disk config. Only the counters are
/// touched, so a remote settings change saved in parallel is not overwritten.
/// Writes the live boost hours to the config immediately. Called periodically
/// and from `MainActivity.onPause` so leaving the app never loses progress.
pub(crate) fn persist_hours() {
    let runtime = match accounts().lock() {
        Ok(list) => list.clone(),
        Err(_) => return,
    };
    if runtime.is_empty() {
        return;
    }

    // Snapshot before taking the config lock to avoid any lock-order inversion
    // with `persist_account` or the remote server.
    let mut snapshots = Vec::new();
    for arc in runtime {
        if let Ok(account) = arc.lock() {
            snapshots.push((
                account.id,
                account.hours_boosted,
                account
                    .games
                    .iter()
                    .map(|game| (game.app_id, game.boosted_hours))
                    .collect::<Vec<_>>(),
            ));
        }
    }

    let _guard = config_write_lock().lock().unwrap();
    let mut config = AppConfig::load();
    let mut changed = false;
    for (id, hours, games) in snapshots {
        let Some(slot) = config.accounts.iter_mut().find(|account| account.id == id) else {
            continue;
        };
        if (slot.hours_boosted - hours).abs() > f64::EPSILON {
            slot.hours_boosted = hours;
            changed = true;
        }
        for game in slot.games.iter_mut() {
            if let Some((_, boosted)) = games.iter().find(|(app_id, _)| *app_id == game.app_id) {
                if (game.boosted_hours - boosted).abs() > f64::EPSILON {
                    game.boosted_hours = *boosted;
                    changed = true;
                }
            }
        }
    }
    if !changed {
        return;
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
}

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

fn next_account_id() -> u64 {
    let mut candidate = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let existing: Vec<u64> = accounts()
        .lock()
        .map(|list| {
            list.iter()
                .filter_map(|a| a.lock().ok().map(|a| a.id))
                .collect()
        })
        .unwrap_or_default();
    while existing.contains(&candidate) {
        candidate += 1;
    }
    candidate
}

fn insert_account(account: Account) -> Result<u64, String> {
    insert_account_inner(account, true)
}

fn insert_account_inner(mut account: Account, clear_games: bool) -> Result<u64, String> {
    let id = account.id;
    let username = account.username.clone();
    if clear_games {
        // A new account starts with an empty game list: the worker fills it from
        // the account's own Steam library on the first successful login.
        account.games.clear();
    }
    persist_account(account.clone())?;

    let arc = Arc::new(Mutex::new(account));
    {
        let mut list = accounts()
            .lock()
            .map_err(|_| "account list lock poisoned".to_string())?;
        list.push(arc.clone());
        telegram::update_accounts_for_bot(&list);
    }
    if RUNNING.load(Ordering::SeqCst) {
        steam::start_boost(arc.clone());
    }

    // Persist the game list the worker discovers after the first login.
    let watcher_user = username.clone();
    std::thread::spawn(move || {
        for _ in 0..90 {
            std::thread::sleep(Duration::from_secs(2));
            let snapshot = match arc.lock() {
                Ok(live) => {
                    if live.games.is_empty() {
                        continue;
                    }
                    live.clone()
                }
                Err(_) => return,
            };
            if let Err(error) = persist_account(snapshot) {
                logger::log_warn(&format!(
                    "Could not save the game list for {watcher_user}: {error}"
                ));
            }
            return;
        }
    });

    logger::log_success(&format!("Added account {username} (ID: {id})"));
    Ok(id)
}

/// Adds a username/password account and starts it when the worker is running.
pub fn add_account(
    username: &str,
    password: &str,
    shared_secret: Option<String>,
    custom_title: Option<String>,
) -> Result<u64, String> {
    let username = username.trim();
    if username.is_empty() {
        return Err("Username cannot be empty".to_string());
    }
    if accounts()
        .lock()
        .map(|list| {
            list.iter().any(|a| {
                a.lock()
                    .map(|a| a.username.eq_ignore_ascii_case(username))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false)
    {
        return Err("This account is already added".to_string());
    }

    let mut account = Account::new(next_account_id());
    account.username = username.to_string();
    account.password = password.trim().to_string();
    if let Some(secret) = shared_secret.filter(|secret| !secret.trim().is_empty()) {
        account.shared_secret = Some(secret.trim().to_string());
    }
    if let Some(title) = custom_title.filter(|title| !title.trim().is_empty()) {
        account.custom_title = title.trim().to_string();
    }
    insert_account(account)
}

/// Adds an account that was authenticated through the QR flow.
pub fn add_account_with_token(username: &str, refresh_token: &str) -> Result<u64, String> {
    let username = username.trim();
    if username.is_empty() {
        return Err("Steam did not return an account name".to_string());
    }
    if refresh_token.trim().is_empty() {
        return Err("Steam did not return a session token".to_string());
    }
    if accounts()
        .lock()
        .map(|list| {
            list.iter().any(|a| {
                a.lock()
                    .map(|a| a.username.eq_ignore_ascii_case(username))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false)
    {
        return Err("This account is already added".to_string());
    }

    let mut account = Account::new(next_account_id());
    account.username = username.to_string();
    account.refresh_token = Some(refresh_token.trim().to_string());
    insert_account(account)
}

/// Imports accounts exported by the desktop app (`accounts.transfer`).
///
/// Passwords are deliberately not exported; the desktop sends the stored Steam
/// session token (and Steam Guard secrets), so imported accounts log in exactly
/// like a QR login and do not depend on the password being known.
pub fn import_pc_accounts(entries: &[Value]) -> (usize, usize, usize) {
    let mut imported = 0usize;
    let mut updated = 0usize;
    let mut skipped = 0usize;
    let runtime = accounts()
        .lock()
        .map(|list| list.clone())
        .unwrap_or_default();

    for entry in entries {
        let username = entry
            .get("username")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if username.is_empty() {
            skipped += 1;
            continue;
        }
        let refresh_token = entry
            .get("refresh_token")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|token| !token.is_empty())
            .map(str::to_string);
        let shared_secret = entry
            .get("shared_secret")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let identity_secret = entry
            .get("identity_secret")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let custom_title = entry
            .get("custom_title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let persona_name = entry
            .get("persona_name")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let avatar_url = entry
            .get("avatar_url")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let steam_id = entry.get("steam_id").and_then(Value::as_u64).unwrap_or(0);
        let proxy = entry
            .get("proxy")
            .and_then(Value::as_str)
            .map(str::to_string);
        let backup_proxy = entry
            .get("backup_proxy")
            .and_then(Value::as_str)
            .map(str::to_string);
        let games = transfer_games(entry.get("games"));

        let existing = runtime
            .iter()
            .find(|arc| {
                arc.lock()
                    .map(|account| account.username.eq_ignore_ascii_case(&username))
                    .unwrap_or(false)
            })
            .cloned();

        if let Some(arc) = existing {
            let snapshot = {
                let Ok(mut account) = arc.lock() else {
                    skipped += 1;
                    continue;
                };
                let mut changed = false;
                if let Some(token) = &refresh_token {
                    if account.refresh_token.as_deref() != Some(token.as_str()) {
                        account.refresh_token = Some(token.clone());
                        changed = true;
                    }
                }
                if let Some(secret) = &shared_secret {
                    if account.shared_secret.as_deref() != Some(secret.as_str()) {
                        account.shared_secret = Some(secret.clone());
                        changed = true;
                    }
                }
                if let Some(secret) = &identity_secret {
                    if account.identity_secret.as_deref() != Some(secret.as_str()) {
                        account.identity_secret = Some(secret.clone());
                        changed = true;
                    }
                }
                if account.steam_id == 0 && steam_id > 0 {
                    account.steam_id = steam_id;
                    changed = true;
                }
                if account.custom_title.is_empty() {
                    if let Some(title) = &custom_title {
                        account.custom_title = title.clone();
                        changed = true;
                    }
                }
                if account.persona_name.is_none() {
                    if let Some(name) = &persona_name {
                        account.persona_name = Some(name.clone());
                        changed = true;
                    }
                }
                if account.avatar_url.is_none() {
                    if let Some(url) = &avatar_url {
                        account.avatar_url = Some(url.clone());
                        changed = true;
                    }
                }
                if account.proxy.is_none() {
                    if let Some(value) = &proxy {
                        account.proxy = Some(value.clone());
                        changed = true;
                    }
                }
                if account.backup_proxy.is_none() {
                    if let Some(value) = &backup_proxy {
                        account.backup_proxy = Some(value.clone());
                        changed = true;
                    }
                }
                if account.games.is_empty() && !games.is_empty() {
                    account.games = games.clone();
                    changed = true;
                }
                if changed {
                    Some(account.clone())
                } else {
                    None
                }
            };
            if let Some(snapshot) = snapshot {
                if persist_account(snapshot).is_ok() {
                    updated += 1;
                } else {
                    skipped += 1;
                }
            } else {
                skipped += 1;
            }
        } else {
            let Some(token) = refresh_token else {
                // No session token means the account cannot log in on the phone
                // without a QR/password login, so leave it on the PC.
                skipped += 1;
                continue;
            };
            let mut account = Account::new(next_account_id());
            account.username = username.clone();
            account.refresh_token = Some(token);
            account.shared_secret = shared_secret;
            account.identity_secret = identity_secret;
            account.steam_id = steam_id;
            account.custom_title = custom_title.unwrap_or_default();
            account.persona_name = persona_name;
            account.avatar_url = avatar_url;
            account.proxy = proxy;
            account.backup_proxy = backup_proxy;
            account.games = games;
            match insert_account_inner(account, false) {
                Ok(_) => imported += 1,
                Err(error) => {
                    logger::log_warn(&format!("PC transfer: could not import {username}: {error}"));
                    skipped += 1;
                }
            }
        }
    }

    logger::log_info(&format!(
        "PC transfer: imported {imported}, updated {updated}, skipped {skipped}"
    ));
    (imported, updated, skipped)
}

fn transfer_games(value: Option<&Value>) -> Vec<GameEntry> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let app_id = item.get("app_id").and_then(Value::as_u64)? as u32;
                    let name = item
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let mut game = GameEntry::new(app_id, name);
                    game.target_hours = item.get("target_hours").and_then(Value::as_f64);
                    game.boosted_hours =
                        item.get("boosted_hours").and_then(Value::as_f64).unwrap_or(0.0);
                    Some(game)
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn delete_account(id: u64) -> Result<(), String> {
    if let Some(arc) = account_arc(id) {
        steam::stop_boost(id, arc);
    }
    {
        let mut list = accounts()
            .lock()
            .map_err(|_| "account list lock poisoned".to_string())?;
        list.retain(|arc| arc.lock().map(|a| a.id != id).unwrap_or(false));
        telegram::update_accounts_for_bot(&list);
    }

    let _guard = config_write_lock().lock().unwrap();
    let mut config = AppConfig::load();
    let before = config.accounts.len();
    config.accounts.retain(|account| account.id != id);
    if config.accounts.len() == before {
        return Err("Account not found".to_string());
    }
    config.save();
    let _ = std::fs::remove_file(AppConfig::config_path().with_extension("bak"));
    logger::log_info(&format!("Deleted account ID {id}"));
    Ok(())
}

pub fn start_account(id: u64) -> Result<(), String> {
    let account = account_arc(id).ok_or_else(|| "account not found".to_string())?;
    steam::start_boost(account);
    Ok(())
}

pub fn stop_account(id: u64) -> Result<(), String> {
    let account = account_arc(id).ok_or_else(|| "account not found".to_string())?;
    steam::stop_boost(id, account);
    Ok(())
}

pub fn restart_account(id: u64) -> Result<(), String> {
    let account = account_arc(id).ok_or_else(|| "account not found".to_string())?;
    steam::restart_boost(id, account);
    Ok(())
}

pub fn submit_guard(id: u64, code: &str) -> Result<(), String> {
    if code.trim().is_empty() {
        return Err("Enter the Steam Guard code first".to_string());
    }
    steam::submit_guard_code(id, code.trim());
    Ok(())
}

/// Adds one game to an account's boost list and hot-reloads its presence.
pub fn add_game_to_account(id: u64, app_id: u32, name: &str) -> Result<(), String> {
    let account = account_arc(id).ok_or_else(|| "account not found".to_string())?;
    let snapshot = {
        let mut live = account
            .lock()
            .map_err(|_| "account lock poisoned".to_string())?;
        if live.games.iter().any(|game| game.app_id == app_id) {
            return Err("This game is already in the list".to_string());
        }
        live.games.push(GameEntry::new(app_id, name.to_string()));
        live.clone()
    };
    persist_account(snapshot.clone())?;
    steam::update_presence(
        id,
        snapshot.games.clone(),
        snapshot.custom_title.clone(),
        snapshot.persona_state,
        snapshot.afk_reply_custom.clone(),
    );
    Ok(())
}

pub fn remove_game_from_account(id: u64, app_id: u32) -> Result<(), String> {
    let account = account_arc(id).ok_or_else(|| "account not found".to_string())?;
    let snapshot = {
        let mut live = account
            .lock()
            .map_err(|_| "account lock poisoned".to_string())?;
        live.games.retain(|game| game.app_id != app_id);
        live.clone()
    };
    persist_account(snapshot.clone())?;
    steam::update_presence(
        id,
        snapshot.games.clone(),
        snapshot.custom_title.clone(),
        snapshot.persona_state,
        snapshot.afk_reply_custom.clone(),
    );
    Ok(())
}

/// Saves the connection extras shown on the account detail page.
#[allow(clippy::too_many_arguments)]
pub fn save_account_extra(
    id: u64,
    proxy: Option<String>,
    backup_proxy: Option<String>,
    preset_enabled: bool,
    preset_games: Vec<GameEntry>,
    preset_start_hour: u8,
    preset_end_hour: u8,
) -> Result<(), String> {
    let account = account_arc(id).ok_or_else(|| "account not found".to_string())?;
    let snapshot = {
        let mut live = account
            .lock()
            .map_err(|_| "account lock poisoned".to_string())?;
        live.proxy = proxy.filter(|value| !value.trim().is_empty());
        live.backup_proxy = backup_proxy.filter(|value| !value.trim().is_empty());
        live.game_preset_enabled = preset_enabled;
        live.preset_games = preset_games;
        live.preset_start_hour = preset_start_hour.min(23);
        live.preset_end_hour = preset_end_hour.min(23);
        live.clone()
    };
    persist_account(snapshot)?;
    Ok(())
}

/// Re-checks VAC / trade bans through the Steam Web API.
pub fn refresh_account_health(id: u64) -> Result<(), String> {
    let account = account_arc(id).ok_or_else(|| "account not found".to_string())?;
    let (steam_id, username) = {
        let live = account
            .lock()
            .map_err(|_| "account lock poisoned".to_string())?;
        (live.steam_id, live.username.clone())
    };
    if steam_id == 0 {
        return Err("The account is not connected yet".to_string());
    }
    let api_key = ui_settings().steam_web_api_key;
    if api_key.trim().is_empty() {
        return Err("Set the Steam Web API key in Settings first".to_string());
    }

    std::thread::spawn(
        move || match account_health::check_steam_bans(steam_id, &api_key) {
            Ok((vac, trade)) => {
                let snapshot = {
                    let mut live = account.lock().unwrap();
                    live.vac_banned = vac;
                    live.trade_banned = trade;
                    live.health_last_checked =
                        Some(chrono::Local::now().format("%H:%M:%S").to_string());
                    live.clone()
                };
                let _ = persist_account(snapshot);
                logger::log_info(&format!(
                    "[{username}] Health check: VAC={vac}, trade ban={trade}"
                ));
            }
            Err(error) => logger::log_warn(&format!("[{username}] Health check failed: {error}")),
        },
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Steam Market: active listings, bulk sell and price history
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct ListingView {
    pub listing_id: String,
    pub name: String,
    pub price: f64,
    pub lowest: Option<f64>,
}

static MARKET_LISTINGS: OnceLock<Mutex<Vec<ListingView>>> = OnceLock::new();
static MARKET_BUSY: AtomicBool = AtomicBool::new(false);
static MARKET_MESSAGE: OnceLock<Mutex<Option<String>>> = OnceLock::new();

fn market_listings_cell() -> &'static Mutex<Vec<ListingView>> {
    MARKET_LISTINGS.get_or_init(|| Mutex::new(Vec::new()))
}

fn market_message_cell() -> &'static Mutex<Option<String>> {
    MARKET_MESSAGE.get_or_init(|| Mutex::new(None))
}

fn set_market_message(message: impl Into<String>) {
    if let Ok(mut cell) = market_message_cell().lock() {
        *cell = Some(message.into());
    }
}

/// Reads the QR web session (refresh token), proxy and identity secret.
fn account_web_session(id: u64) -> Result<(u64, String, Option<String>, Option<String>), String> {
    let account = account_arc(id).ok_or_else(|| "account not found".to_string())?;
    let live = account
        .lock()
        .map_err(|_| "account lock poisoned".to_string())?;
    let token = live.refresh_token.clone().unwrap_or_default();
    if token.trim().is_empty() {
        return Err(
            "QR login is required for Steam Market actions (add the account with QR).".to_string(),
        );
    }
    Ok((
        live.steam_id,
        token,
        live.proxy.clone(),
        live.identity_secret.clone(),
    ))
}

/// Loads the account's active Steam Market listings in the background.
pub fn load_market_listings(id: u64) {
    if MARKET_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    set_market_message("Loading listings...");
    let context = account_web_session(id);
    std::thread::spawn(move || {
        let result = match context {
            Ok((_steam_id, token, proxy, _identity)) => {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                match runtime {
                    Ok(runtime) => runtime.block_on(
                        supbooster_core::inventory::fetch_my_market_listings(Some(token), proxy),
                    ),
                    Err(error) => Err(format!("runtime: {error}")),
                }
            }
            Err(error) => Err(error),
        };
        match result {
            Ok(listings) => {
                let views: Vec<ListingView> = listings
                    .into_iter()
                    .map(|listing| ListingView {
                        listing_id: listing.listing_id,
                        name: listing.name,
                        price: listing.listed_price_usd,
                        lowest: listing.market_lowest_usd,
                    })
                    .collect();
                let count = views.len();
                if let Ok(mut cell) = market_listings_cell().lock() {
                    *cell = views;
                }
                set_market_message(format!("{count} active listings loaded"));
            }
            Err(error) => {
                logger::log_warn(&format!("Market listings failed: {error}"));
                set_market_message(error);
            }
        }
        MARKET_BUSY.store(false, Ordering::SeqCst);
    });
}

/// Returns `(listings, message, busy)` for the inventory page.
pub fn market_listings() -> (Vec<ListingView>, Option<String>, bool) {
    let listings = market_listings_cell()
        .lock()
        .map(|cell| cell.clone())
        .unwrap_or_default();
    let message = market_message_cell()
        .lock()
        .ok()
        .and_then(|cell| cell.clone());
    (listings, message, MARKET_BUSY.load(Ordering::SeqCst))
}

/// Cancels one active listing in the background.
pub fn cancel_market_listing(id: u64, listing_id: String) {
    let context = account_web_session(id);
    std::thread::spawn(move || match context {
        Ok((_steam_id, token, proxy, _identity)) => {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            match runtime {
                Ok(runtime) => {
                    match runtime.block_on(supbooster_core::inventory::cancel_market_listing(
                        &listing_id,
                        Some(token),
                        proxy,
                    )) {
                        Ok(()) => {
                            if let Ok(mut cell) = market_listings_cell().lock() {
                                cell.retain(|listing| listing.listing_id != listing_id);
                            }
                            set_market_message("Listing cancelled");
                        }
                        Err(error) => {
                            logger::log_warn(&format!("Cancel listing failed: {error}"));
                            set_market_message(error);
                        }
                    }
                }
                Err(error) => set_market_message(format!("runtime: {error}")),
            }
        }
        Err(error) => set_market_message(error),
    });
}

/// Sells duplicate marketable cards (keeps one copy per market hash name).
pub fn sell_duplicate_cards(id: u64) -> Result<usize, String> {
    let (steam_id, token, proxy, identity) = account_web_session(id)?;
    let items = supbooster_core::inventory::get_cached_detailed_inventory(steam_id);
    if items.is_empty() {
        return Err("No cached inventory. Refresh the inventory first.".to_string());
    }
    let settings = ui_settings();
    let report = supbooster_core::trade_rules::find_duplicate_items_for_account(
        &items,
        &settings,
        settings.trade_keep_min_copies.max(1),
    );
    if report.duplicate_asset_ids.is_empty() {
        return Err("No duplicate marketable cards found.".to_string());
    }
    let targets: Vec<supbooster_core::data::InventoryItem> = items
        .into_iter()
        .filter(|item| report.duplicate_asset_ids.contains(&item.asset_id))
        .filter(|item| item.marketable && item.app_id == 753)
        .collect();
    if targets.is_empty() {
        return Err("No duplicate marketable cards found.".to_string());
    }
    let count = targets.len();
    let strategy = settings.sell_strategy;
    let offset = settings.sell_custom_offset;
    set_market_message(format!("Selling {count} duplicate cards..."));
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let result = match runtime {
            Ok(runtime) => runtime.block_on(supbooster_core::inventory::execute_bulk_sell(
                &targets,
                strategy,
                offset,
                Some(token),
                steam_id,
                proxy,
                identity,
            )),
            Err(error) => {
                set_market_message(format!("runtime: {error}"));
                return;
            }
        };
        let message = if result.total_sold > 0 {
            format!(
                "Sold {} cards for {:.2}$ (net {:.2}$). {} errors.{}",
                result.total_sold,
                result.total_gross,
                result.total_net,
                result.error_count,
                if result.requires_mobile_confirmation {
                    " Mobile confirmation required in the Steam app."
                } else {
                    ""
                }
            )
        } else {
            result
                .error_message
                .unwrap_or_else(|| "No cards were sold.".to_string())
        };
        logger::log_info(&format!("Bulk sell: {message}"));
        set_market_message(message);
    });
    Ok(count)
}

/// Price history stats for a market hash name: `(prices, min)`.
pub fn price_history(market_hash_name: &str) -> Option<(Vec<f64>, Option<f64>)> {
    supbooster_core::inventory::get_price_history_stats(market_hash_name)
}

// ---------------------------------------------------------------------------
// Desktop-parity actions: trade consolidation, gifts, repricing, auto-sell,
// free games and CSV exports.
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct TradeResultView {
    pub source: String,
    pub target: String,
    pub item_count: usize,
    pub status: String,
    pub message: String,
}

static TRADE_RESULTS: OnceLock<Mutex<Vec<TradeResultView>>> = OnceLock::new();
static TRADE_BUSY: AtomicBool = AtomicBool::new(false);
static ACTION_MESSAGE: OnceLock<Mutex<String>> = OnceLock::new();
static BUSY_FREE_GAMES: AtomicBool = AtomicBool::new(false);
static BUSY_GIFTS: AtomicBool = AtomicBool::new(false);
static BUSY_REPRICE: AtomicBool = AtomicBool::new(false);
static BUSY_AUTOSELL: AtomicBool = AtomicBool::new(false);
static BUSY_FRIEND: AtomicBool = AtomicBool::new(false);
static BUSY_DISCOVERY: AtomicBool = AtomicBool::new(false);
static TRADE_URL_RESULT: OnceLock<Mutex<Option<(bool, String)>>> = OnceLock::new();

fn trade_url_cell() -> &'static Mutex<Option<(bool, String)>> {
    TRADE_URL_RESULT.get_or_init(|| Mutex::new(None))
}

/// Resolves the account's trade URL from its QR web session in the background.
pub fn request_trade_url(id: u64) {
    let (_, token, proxy, _) = match account_web_session(id) {
        Ok(values) => values,
        Err(error) => {
            set_action_message(error);
            return;
        }
    };
    if let Ok(mut cell) = trade_url_cell().lock() {
        *cell = None;
    }
    set_action_message("Fetching trade URL...");
    steam::get_runtime().spawn(async move {
        let result = supbooster_core::inventory::fetch_account_trade_url(token, proxy).await;
        if let Ok(mut cell) = trade_url_cell().lock() {
            *cell = Some(match result {
                Ok(url) => (true, url),
                Err(error) => (false, error),
            });
        }
    });
}

pub fn take_trade_url_result() -> Option<(bool, String)> {
    trade_url_cell()
        .lock()
        .ok()
        .and_then(|mut cell| cell.take())
}

/// Clears the per-account earnings counters (Inventory value is untouched).
pub fn reset_account_stats() {
    if let Ok(list) = accounts().lock() {
        for arc in list.iter() {
            if let Ok(mut live) = arc.lock() {
                live.total_cards_earned = 0;
                live.total_items_sold = 0;
                live.total_gross_earned = 0.0;
                live.total_net_earned = 0.0;
                let snapshot = live.clone();
                drop(live);
                let _ = persist_account(snapshot);
            }
        }
    }
    set_action_message("Account statistics reset.".to_string());
}

fn trade_results_cell() -> &'static Mutex<Vec<TradeResultView>> {
    TRADE_RESULTS.get_or_init(|| Mutex::new(Vec::new()))
}

fn action_message_cell() -> &'static Mutex<String> {
    ACTION_MESSAGE.get_or_init(|| Mutex::new(String::new()))
}

pub fn set_action_message(message: impl Into<String>) {
    if let Ok(mut cell) = action_message_cell().lock() {
        *cell = message.into();
    }
}

pub fn action_message() -> String {
    action_message_cell()
        .lock()
        .map(|cell| cell.clone())
        .unwrap_or_default()
}

pub fn trade_results() -> (Vec<TradeResultView>, bool) {
    let results = trade_results_cell()
        .lock()
        .map(|cell| cell.clone())
        .unwrap_or_default();
    (results, TRADE_BUSY.load(Ordering::SeqCst))
}

pub fn trade_busy() -> bool {
    TRADE_BUSY.load(Ordering::SeqCst)
}

/// Saves the optional shared/identity secrets and the custom AFK reply.
pub fn save_account_credentials(
    id: u64,
    shared_secret: Option<String>,
    identity_secret: Option<String>,
    afk_reply: String,
) -> Result<(), String> {
    let account = account_arc(id).ok_or_else(|| "account not found".to_string())?;
    let snapshot = {
        let mut live = account
            .lock()
            .map_err(|_| "account lock poisoned".to_string())?;
        live.shared_secret = shared_secret.filter(|value| !value.trim().is_empty());
        live.identity_secret = identity_secret.filter(|value| !value.trim().is_empty());
        live.afk_reply_custom = if afk_reply.trim().is_empty() {
            None
        } else {
            Some(afk_reply.trim().to_string())
        };
        live.clone()
    };
    persist_account(snapshot)?;
    Ok(())
}

struct TradeSource {
    username: String,
    steam_id: u64,
    token: Option<String>,
    proxy: Option<String>,
    identity: Option<String>,
}

/// Consolidates every tradable item of the selected source accounts into the
/// target (main) account, honouring lock/whitelist rules and chunk size.
pub fn run_consolidate(
    target_id: u64,
    source_ids: Vec<u64>,
    cards_only: bool,
) -> Result<(), String> {
    if TRADE_BUSY.swap(true, Ordering::SeqCst) {
        return Err("A trade batch is already running.".to_string());
    }
    let settings = ui_settings();
    let target = match account_arc(target_id) {
        Some(account) => account,
        None => {
            TRADE_BUSY.store(false, Ordering::SeqCst);
            return Err("Target account not found.".to_string());
        }
    };
    let (target_user, target_sid, _target_proxy) = {
        let live = target
            .lock()
            .map_err(|_| "account lock poisoned".to_string())?;
        (live.username.clone(), live.steam_id, live.proxy.clone())
    };
    if target_sid == 0 {
        TRADE_BUSY.store(false, Ordering::SeqCst);
        return Err("The target account is not connected yet (no SteamID).".to_string());
    }

    let mut sources = Vec::new();
    for id in source_ids {
        if id == target_id {
            continue;
        }
        if let Some(arc) = account_arc(id) {
            if let Ok(live) = arc.lock() {
                if live.steam_id == 0 {
                    continue;
                }
                sources.push(TradeSource {
                    username: live.username.clone(),
                    steam_id: live.steam_id,
                    token: live.refresh_token.clone(),
                    proxy: live.proxy.clone(),
                    identity: live.identity_secret.clone(),
                });
            }
        }
    }
    if sources.is_empty() {
        TRADE_BUSY.store(false, Ordering::SeqCst);
        return Err("No source accounts selected.".to_string());
    }

    if let Ok(mut results) = trade_results_cell().lock() {
        results.clear();
    }
    set_action_message("Creating trade offers...");

    steam::get_runtime().spawn(async move {
        use supbooster_core::data::TradeHistoryEntry;
        use supbooster_core::inventory::{
            execute_consolidate_trade_chunked, fetch_detailed_inventory,
            get_cached_detailed_inventory, invalidate_inventory_cache,
            set_cached_detailed_inventory, TradeOfferStatus,
        };
        use supbooster_core::trade_rules::is_item_allowed_for_trade;

        let mut collected: Vec<TradeResultView> = Vec::new();
        let mut total_items = 0usize;
        for source in sources {
            let mut items = get_cached_detailed_inventory(source.steam_id);
            if items.is_empty() {
                items = fetch_detailed_inventory(source.steam_id, source.proxy.clone()).await;
                if !items.is_empty() {
                    set_cached_detailed_inventory(source.steam_id, items.clone());
                }
            }
            let chosen: Vec<_> = items
                .into_iter()
                .filter(|item| {
                    item.tradable
                        && (!cards_only || item.app_id == 753)
                        && is_item_allowed_for_trade(item, &settings)
                })
                .collect();
            if chosen.is_empty() {
                continue;
            }
            total_items += chosen.len();
            let chunked = execute_consolidate_trade_chunked(
                source.username.clone(),
                target_user.clone(),
                target_sid,
                None,
                chosen,
                source.token,
                source.proxy,
                source.identity,
                settings.trade_chunk_size,
                Some(&settings),
            )
            .await;
            for result in chunked.results {
                let status = match result.status {
                    TradeOfferStatus::Sent => "Sent",
                    TradeOfferStatus::PendingConfirmation => "Pending",
                    TradeOfferStatus::Error => "Error",
                }
                .to_string();
                supbooster_core::data::record_trade_history(TradeHistoryEntry {
                    timestamp: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
                    source_username: result.source_username.clone(),
                    target_username: result.target_username.clone(),
                    item_count: result.item_count,
                    status: status.clone(),
                    message: result.message.clone(),
                });
                collected.push(TradeResultView {
                    source: result.source_username,
                    target: result.target_username,
                    item_count: result.item_count,
                    status,
                    message: result.message,
                });
            }
            invalidate_inventory_cache(source.steam_id);
        }
        if let Ok(mut results) = trade_results_cell().lock() {
            *results = collected.clone();
        }
        let errors = collected.iter().filter(|r| r.status == "Error").count();
        if collected.is_empty() {
            set_action_message("No tradable items matched the current rules.".to_string());
        } else if errors > 0 {
            set_action_message(format!(
                "Trade batch finished: {} offer(s), {errors} error(s).",
                collected.len()
            ));
        } else {
            set_action_message(format!(
                "Trade batch finished: {} offer(s), {total_items} item(s).",
                collected.len()
            ));
        }
        TRADE_BUSY.store(false, Ordering::SeqCst);
    });
    Ok(())
}

/// Accepts all incoming gift trade offers for one account.
pub fn accept_gifts(id: u64) -> Result<(), String> {
    if BUSY_GIFTS.swap(true, Ordering::SeqCst) {
        return Err("Gift acceptance is already running.".to_string());
    }
    let (steam_id, token, proxy, _) = match account_web_session(id) {
        Ok(values) => values,
        Err(error) => {
            BUSY_GIFTS.store(false, Ordering::SeqCst);
            return Err(error);
        }
    };
    let username = account_arc(id)
        .and_then(|arc| arc.lock().ok().map(|live| live.username.clone()))
        .unwrap_or_default();
    let api_key = ui_settings().steam_web_api_key;
    set_action_message("Accepting gift offers...");
    steam::get_runtime().spawn(async move {
        use supbooster_core::inventory::{
            fetch_and_accept_gift_offers, invalidate_inventory_cache,
        };
        let key = if api_key.trim().is_empty() {
            None
        } else {
            Some(api_key)
        };
        match fetch_and_accept_gift_offers(&username, Some(token), proxy, key).await {
            Ok((accepted, total)) => {
                invalidate_inventory_cache(steam_id);
                set_action_message(format!("Gifts accepted: {accepted}/{total}."));
            }
            Err(error) => set_action_message(format!("Gift acceptance failed: {error}")),
        }
        BUSY_GIFTS.store(false, Ordering::SeqCst);
    });
    Ok(())
}

/// Makes every alt account friends with the target main account.
pub fn friend_alts(target_id: u64) -> Result<(), String> {
    if BUSY_FRIEND.swap(true, Ordering::SeqCst) {
        return Err("Friend requests are already running.".to_string());
    }
    let main = match account_arc(target_id) {
        Some(account) => account,
        None => {
            BUSY_FRIEND.store(false, Ordering::SeqCst);
            return Err("Main account not found.".to_string());
        }
    };
    let (main_user, main_sid, main_token, main_proxy) = {
        let live = main
            .lock()
            .map_err(|_| "account lock poisoned".to_string())?;
        (
            live.username.clone(),
            live.steam_id,
            live.refresh_token.clone(),
            live.proxy.clone(),
        )
    };
    let mut alts = Vec::new();
    if let Ok(list) = accounts().lock() {
        for arc in list.iter() {
            if let Ok(live) = arc.lock() {
                if live.id == target_id || live.steam_id == 0 {
                    continue;
                }
                alts.push((
                    live.username.clone(),
                    live.steam_id,
                    live.refresh_token.clone(),
                    live.proxy.clone(),
                ));
            }
        }
    }
    if alts.is_empty() {
        BUSY_FRIEND.store(false, Ordering::SeqCst);
        return Err("No alt accounts available.".to_string());
    }
    set_action_message("Sending friend requests...");
    steam::get_runtime().spawn(async move {
        use supbooster_core::inventory::auto_friend_alts_and_main;
        match auto_friend_alts_and_main(main_sid, main_user, main_token, main_proxy, alts).await {
            Ok((added, total)) => {
                set_action_message(format!("Friend requests: {added}/{total} succeeded."))
            }
            Err(error) => set_action_message(format!("Friend requests failed: {error}")),
        }
        BUSY_FRIEND.store(false, Ordering::SeqCst);
    });
    Ok(())
}

/// Re-lists every active market listing that is undercut by the lowest price.
pub fn reprice_listings(id: u64) -> Result<(), String> {
    if BUSY_REPRICE.swap(true, Ordering::SeqCst) {
        return Err("Repricing is already running.".to_string());
    }
    let (steam_id, token, proxy, _) = match account_web_session(id) {
        Ok(values) => values,
        Err(error) => {
            BUSY_REPRICE.store(false, Ordering::SeqCst);
            return Err(error);
        }
    };
    let settings = ui_settings();
    set_action_message("Repricing undercut listings...");
    steam::get_runtime().spawn(async move {
        use supbooster_core::inventory::auto_reprice_undercut_listings;
        match auto_reprice_undercut_listings(Some(token), steam_id, proxy, &settings).await {
            Ok((scanned, repriced)) => {
                set_action_message(format!("Repriced {repriced} of {scanned} listing(s)."))
            }
            Err(error) => set_action_message(format!("Repricing failed: {error}")),
        }
        BUSY_REPRICE.store(false, Ordering::SeqCst);
    });
    Ok(())
}

/// Sells the explicitly selected asset IDs with the chosen strategy.
pub fn sell_selected(
    id: u64,
    asset_ids: Vec<String>,
    strategy: supbooster_core::data::SellStrategy,
    custom_offset: f64,
) -> Result<(), String> {
    if BUSY_AUTOSELL.swap(true, Ordering::SeqCst) {
        return Err("A sell operation is already running.".to_string());
    }
    let (steam_id, token, proxy, identity) = match account_web_session(id) {
        Ok(values) => values,
        Err(error) => {
            BUSY_AUTOSELL.store(false, Ordering::SeqCst);
            return Err(error);
        }
    };
    let items: Vec<_> = supbooster_core::inventory::get_cached_detailed_inventory(steam_id)
        .into_iter()
        .filter(|item| asset_ids.iter().any(|asset| asset == &item.asset_id))
        .collect();
    if items.is_empty() {
        BUSY_AUTOSELL.store(false, Ordering::SeqCst);
        return Err(
            "No cached items matched the selection. Refresh the inventory first.".to_string(),
        );
    }
    set_action_message("Listing selected items...");
    steam::get_runtime().spawn(async move {
        use supbooster_core::inventory::{execute_bulk_sell, invalidate_inventory_cache};
        let result = execute_bulk_sell(
            &items,
            strategy,
            custom_offset,
            Some(token),
            steam_id,
            proxy,
            identity,
        )
        .await;
        if result.total_sold > 0 {
            set_action_message(format!(
                "Sold {} item(s): ${:.2} gross / ${:.2} net.",
                result.total_sold, result.total_gross, result.total_net
            ));
        } else if let Some(error) = result.error_message {
            set_action_message(format!("Sell failed: {error}"));
        } else {
            set_action_message("No items were sold.".to_string());
        }
        invalidate_inventory_cache(steam_id);
        BUSY_AUTOSELL.store(false, Ordering::SeqCst);
    });
    Ok(())
}

/// Runs the smart auto-sell pass for one account using the saved rules.
pub fn smart_auto_sell(id: u64) -> Result<(), String> {
    if BUSY_AUTOSELL.swap(true, Ordering::SeqCst) {
        return Err("Auto-sell is already running.".to_string());
    }
    let (steam_id, token, proxy, identity) = match account_web_session(id) {
        Ok(values) => values,
        Err(error) => {
            BUSY_AUTOSELL.store(false, Ordering::SeqCst);
            return Err(error);
        }
    };
    let settings = ui_settings();
    set_action_message("Smart auto-sell running...");
    steam::get_runtime().spawn(async move {
        use supbooster_core::inventory::run_smart_auto_sell_for_account;
        let result =
            run_smart_auto_sell_for_account(Some(token), steam_id, proxy, identity, &settings)
                .await;
        if result.total_sold > 0 {
            set_action_message(format!(
                "Auto-sold {} item(s), ${:.2} net.",
                result.total_sold, result.total_net
            ));
        } else if let Some(error) = result.error_message {
            set_action_message(format!("Auto-sell: {error}"));
        } else {
            set_action_message("Auto-sell finished: no matching items.".to_string());
        }
        BUSY_AUTOSELL.store(false, Ordering::SeqCst);
    });
    Ok(())
}

/// Scans and claims all currently free Steam games on every connected account.
pub fn claim_free_games() {
    if BUSY_FREE_GAMES.swap(true, Ordering::SeqCst) {
        return;
    }
    set_action_message("Scanning free games...");
    steam::get_runtime().spawn(async move {
        use supbooster_core::free_games::find_all_claimable_free_games;
        let scan = find_all_claimable_free_games().await;
        let appids = scan.all_appids();
        let total = appids.len();
        let sent = steam::claim_free_games_all_active(appids);
        set_action_message(format!(
            "Free games: {total} found, claim request sent to {sent} account(s)."
        ));
        BUSY_FREE_GAMES.store(false, Ordering::SeqCst);
    });
}

/// Completes the Steam Discovery Queue for one account.
pub fn complete_discovery(id: u64) -> Result<(), String> {
    if BUSY_DISCOVERY.swap(true, Ordering::SeqCst) {
        return Err("Discovery queue is already running.".to_string());
    }
    let account = account_arc(id).ok_or_else(|| "account not found".to_string())?;
    let (username, token, proxy) = {
        let live = account
            .lock()
            .map_err(|_| "account lock poisoned".to_string())?;
        (
            live.username.clone(),
            live.refresh_token.clone(),
            live.proxy.clone(),
        )
    };
    set_action_message("Completing discovery queue...");
    steam::get_runtime().spawn(async move {
        use supbooster_core::free_games::complete_discovery_queue;
        match complete_discovery_queue(&username, token.as_deref(), proxy.as_deref()).await {
            Ok(count) => set_action_message(format!("Discovery queue: {count} page(s) cleared.")),
            Err(error) => set_action_message(format!("Discovery queue failed: {error}")),
        }
        BUSY_DISCOVERY.store(false, Ordering::SeqCst);
    });
    Ok(())
}

pub fn trade_history() -> Vec<supbooster_core::data::TradeHistoryEntry> {
    supbooster_core::data::get_trade_history()
}

pub fn clear_trade_history() {
    supbooster_core::data::clear_trade_history();
}

/// CSV of the recent card drops for the Logs/Data export section.
pub fn card_drops_csv() -> String {
    let mut out = String::from("timestamp,username,game,card,price\n");
    for drop in supbooster_core::inventory::get_recent_card_drops() {
        out.push_str(&format!(
            "\"{}\",\"{}\",\"{}\",\"{}\",\"{}\"\n",
            drop.timestamp.replace('"', "'"),
            drop.username.replace('"', "'"),
            drop.game_name.replace('"', "'"),
            drop.card_name.replace('"', "'"),
            drop.market_price.replace('"', "'"),
        ));
    }
    out
}

/// CSV of every account with hours and earnings.
pub fn accounts_csv() -> String {
    let mut out =
        String::from("username,steam_id,hours_boosted,status,items_sold,gross_usd,net_usd\n");
    if let Ok(list) = accounts().lock() {
        for arc in list.iter() {
            if let Ok(live) = arc.lock() {
                out.push_str(&format!(
                    "\"{}\",{},{:.2},\"{}\",{},{:.2},{:.2}\n",
                    live.username.replace('"', "'"),
                    live.steam_id,
                    live.hours_boosted,
                    status_label(&live.status).replace('"', "'"),
                    live.total_items_sold,
                    live.total_gross_earned,
                    live.total_net_earned,
                ));
            }
        }
    }
    out
}
