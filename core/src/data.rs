use crate::crypto::{decrypt_string, encrypt_string};
use crate::i18n::Language;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, RwLock};

static GLOBAL_SETTINGS: OnceLock<RwLock<AppSettings>> = OnceLock::new();

pub fn get_global_settings() -> AppSettings {
    GLOBAL_SETTINGS
        .get_or_init(|| RwLock::new(AppSettings::default()))
        .read()
        .unwrap()
        .clone()
}

pub fn update_global_settings(settings: &AppSettings) {
    let lock = GLOBAL_SETTINGS.get_or_init(|| RwLock::new(settings.clone()));
    if let Ok(mut w) = lock.write() {
        *w = settings.clone();
    }
}

pub fn update_language_and_save(new_lang: Language) {
    let mut config = AppConfig::load();
    config.settings.language = new_lang;
    config.save();
}

pub fn save_web_app_url(url: &str) {
    let mut config = AppConfig::load();
    config.settings.web_app_url = url.trim().to_string();
    config.save();
}

pub fn urlencoding_encode(s: &str) -> String {
    let mut result = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~' {
            result.push(b as char);
        } else {
            result.push_str(&format!("%{:02X}", b));
        }
    }
    result
}

pub const POPULAR_GAMES: &[(&str, u32)] = &[
    ("Counter-Strike 2", 730),
    ("Dota 2", 570),
    ("Team Fortress 2", 440),
    ("Terraria", 105600),
    ("Grand Theft Auto V", 271590),
    ("Rust", 252490),
    ("Apex Legends", 1172470),
    ("Valheim", 892970),
    ("Stardew Valley", 413150),
    ("Among Us", 945360),
    ("Cyberpunk 2077", 1091500),
    ("Elden Ring", 1245620),
    ("RimWorld", 294100),
    ("Hollow Knight", 367520),
    ("Dead by Daylight", 381210),
    ("Path of Exile", 238960),
    ("Monster Hunter: World", 582010),
    ("PUBG: BATTLEGROUNDS", 578080),
    ("The Forest", 242760),
    ("No Man's Sky", 275850),
    ("Subnautica", 264710),
    ("Hades", 1145360),
    ("Deep Rock Galactic", 548430),
    ("Risk of Rain 2", 632360),
    ("Satisfactory", 526870),
    ("Baldur's Gate 3", 1086940),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    System,
    HyperGlass,
}

impl<'de> Deserialize<'de> for ThemeMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        Ok(match s.as_str() {
            "Light" => ThemeMode::Light,
            "System" => ThemeMode::System,
            "HyperGlass" | "LiquidGlass" => ThemeMode::HyperGlass,
            // Gracefully migrate removed Blur / Transparent setting to Dark
            "Blur" | "Transparent" | "Dark" | _ => ThemeMode::Dark,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DisplayCurrency {
    #[default]
    Usd,
    Try,
    Eur,
    Rub,
    Gbp,
}

impl DisplayCurrency {
    pub fn symbol(self) -> &'static str {
        match self {
            DisplayCurrency::Usd => "$",
            DisplayCurrency::Try => "₺",
            DisplayCurrency::Eur => "€",
            DisplayCurrency::Rub => "₽",
            DisplayCurrency::Gbp => "£",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            DisplayCurrency::Usd => "USD",
            DisplayCurrency::Try => "TRY",
            DisplayCurrency::Eur => "EUR",
            DisplayCurrency::Rub => "RUB",
            DisplayCurrency::Gbp => "GBP",
        }
    }

    pub fn format_usd(self, usd: f64) -> String {
        let converted = convert_usd_to(usd, self);
        format!("{}{:.2}", self.symbol(), converted)
    }
}

static EXCHANGE_RATES: OnceLock<Mutex<[f64; 5]>> = OnceLock::new();

fn exchange_rate_store() -> &'static Mutex<[f64; 5]> {
    // Fallback rates [USD, TRY, EUR, RUB, GBP]; updated asynchronously when fetched live
    EXCHANGE_RATES.get_or_init(|| Mutex::new([1.0, 35.0, 0.93, 98.0, 0.79]))
}

pub fn update_exchange_rates(try_r: f64, eur_r: f64, rub_r: f64, gbp_r: f64) {
    if let Ok(mut g) = exchange_rate_store().lock() {
        if try_r > 1.0 && try_r < 200.0 {
            g[1] = try_r;
        }
        if eur_r > 0.2 && eur_r < 5.0 {
            g[2] = eur_r;
        }
        if rub_r > 5.0 && rub_r < 500.0 {
            g[3] = rub_r;
        }
        if gbp_r > 0.2 && gbp_r < 5.0 {
            g[4] = gbp_r;
        }
    }
}

pub fn convert_usd_to(usd: f64, currency: DisplayCurrency) -> f64 {
    let rates = exchange_rate_store()
        .lock()
        .map(|g| *g)
        .unwrap_or([1.0, 35.0, 0.93, 98.0, 0.79]);
    let mult = match currency {
        DisplayCurrency::Usd => rates[0],
        DisplayCurrency::Try => rates[1],
        DisplayCurrency::Eur => rates[2],
        DisplayCurrency::Rub => rates[3],
        DisplayCurrency::Gbp => rates[4],
    };
    usd * mult
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SellStrategy {
    #[default]
    Undercut, // En düşük listelemenin altına kır (-0.01)
    QuickSell,       // Hızlı indirimli satış (-%8)
    MarketPrice,     // Normal / Medyan Pazar Fiyatı
    CustomOffset,    // Özel / Manuel Ofset
    HighestBuyOrder, // Anlık En Yüksek Alım Emrinden Sat (Buy Order)
}

impl SellStrategy {
    pub fn compute_price(self, market_price: f64, custom_offset: f64) -> f64 {
        match self {
            SellStrategy::Undercut => (market_price - 0.01).max(0.03),
            SellStrategy::QuickSell => (market_price * 0.92).max(0.03),
            SellStrategy::MarketPrice => market_price.max(0.03),
            SellStrategy::CustomOffset => (market_price + custom_offset).max(0.03),
            SellStrategy::HighestBuyOrder => (market_price * 0.88).max(0.03),
        }
    }
}

/// HyperGlass defaults: [frost, tint, refraction, saturation, surface] matching rustyfiles LookParams::DEFAULT + surface 50.
pub const HG_DEFAULT: [u8; 5] = [52, 50, 67, 62, 50];

fn default_blur_level() -> f32 {
    6.0
}
fn default_hg_frost() -> u8 {
    HG_DEFAULT[0]
}
fn default_hg_tint() -> u8 {
    HG_DEFAULT[1]
}
fn default_hg_refraction() -> u8 {
    HG_DEFAULT[2]
}
fn default_hg_saturation() -> u8 {
    HG_DEFAULT[3]
}
fn default_hg_surface() -> u8 {
    HG_DEFAULT[4]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomThemeColors {
    pub surface: [u8; 3], // Window general / surface tint
    pub text: [u8; 3],    // Text color
    pub accent: [u8; 3],  // Accent color
    #[serde(default)]
    pub glass_alpha: u8, // Legacy saved field kept for config compatibility
    #[serde(default = "default_blur_level")]
    pub blur_level: f32, // Legacy saved field kept for config compatibility
    #[serde(default = "default_hg_frost")]
    pub hg_frost: u8,
    #[serde(default = "default_hg_tint")]
    pub hg_tint: u8,
    #[serde(default = "default_hg_refraction")]
    pub hg_refraction: u8,
    #[serde(default = "default_hg_saturation")]
    pub hg_saturation: u8,
    #[serde(default = "default_hg_surface")]
    pub hg_surface: u8,
    #[serde(default)]
    pub hg_freeze_behind: bool,
}

impl Default for CustomThemeColors {
    fn default() -> Self {
        Self {
            surface: [22, 26, 36],
            text: [198, 212, 223],
            accent: [26, 159, 255],
            glass_alpha: 180,
            blur_level: 6.0,
            hg_frost: HG_DEFAULT[0],
            hg_tint: HG_DEFAULT[1],
            hg_refraction: HG_DEFAULT[2],
            hg_saturation: HG_DEFAULT[3],
            hg_surface: HG_DEFAULT[4],
            hg_freeze_behind: false,
        }
    }
}

impl CustomThemeColors {
    pub fn reset_hyperglass(&mut self) {
        self.hg_frost = HG_DEFAULT[0];
        self.hg_tint = HG_DEFAULT[1];
        self.hg_refraction = HG_DEFAULT[2];
        self.hg_saturation = HG_DEFAULT[3];
        self.hg_surface = HG_DEFAULT[4];
        self.hg_freeze_behind = false;
    }

    pub fn light_default() -> Self {
        Self {
            surface: [245, 247, 250],
            text: [25, 30, 36],
            accent: [26, 140, 240],
            glass_alpha: 200,
            blur_level: 6.0,
            hg_frost: HG_DEFAULT[0],
            hg_tint: HG_DEFAULT[1],
            hg_refraction: HG_DEFAULT[2],
            hg_saturation: HG_DEFAULT[3],
            hg_surface: HG_DEFAULT[4],
            hg_freeze_behind: false,
        }
    }

    pub fn dark_default() -> Self {
        Self::default()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ActiveDropGame {
    pub app_id: u32,
    pub name: String,
    pub remaining_cards: u32,
    pub cards_dropped: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct InventoryItem {
    pub asset_id: String,
    pub class_id: String,
    pub instance_id: String,
    pub name: String,
    pub market_hash_name: String,
    pub icon_url: String,
    pub item_type: String,
    pub game_name: String,
    pub app_id: u32,
    pub amount: u32,
    pub marketable: bool,
    pub tradable: bool,
    pub market_price: Option<f64>,
    pub user_receives: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PriceHistoryEntry {
    pub timestamp: String,
    pub price: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PriceHistory {
    pub entries: Vec<PriceHistoryEntry>,
    #[serde(default)]
    pub max_entries: usize,
}

impl PriceHistory {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            max_entries: 100,
        }
    }

    pub fn add(&mut self, timestamp: String, price: f64) {
        self.entries.push(PriceHistoryEntry { timestamp, price });
        if self.entries.len() > self.max_entries {
            self.entries.remove(0);
        }
    }

    pub fn get_entries(&self) -> &[PriceHistoryEntry] {
        &self.entries
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PersonaState {
    #[default]
    Online, // 1: Çevrimiçi (Aktif)
    Invisible, // 7: Görünmez
    Away,      // 3: Uzakta
    Busy,      // 2: Meşgul
}

impl PersonaState {
    pub fn to_u32(self) -> u32 {
        match self {
            PersonaState::Online => 1,
            PersonaState::Invisible => 7,
            PersonaState::Away => 3,
            PersonaState::Busy => 2,
        }
    }

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        self.localized_label(Language::English)
    }

    pub fn localized_label(self, lang: Language) -> &'static str {
        match (self, lang) {
            (PersonaState::Online, Language::English) => "🟢 Online",
            (PersonaState::Online, Language::Turkish) => "🟢 Çevrimiçi",
            (PersonaState::Online, Language::Russian) => "🟢 В сети",
            (PersonaState::Invisible, Language::English) => "👻 Invisible (Offline)",
            (PersonaState::Invisible, Language::Turkish) => "👻 Görünmez (Çevrimdışı)",
            (PersonaState::Invisible, Language::Russian) => "👻 Невидимый (Офлайн)",
            (PersonaState::Away, Language::English) => "🟡 Away",
            (PersonaState::Away, Language::Turkish) => "🟡 Uzakta",
            (PersonaState::Away, Language::Russian) => "🟡 Нет на месте",
            (PersonaState::Busy, Language::English) => "🔴 Busy",
            (PersonaState::Busy, Language::Turkish) => "🔴 Meşgul",
            (PersonaState::Busy, Language::Russian) => "🔴 Занят",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameEntry {
    pub app_id: u32,
    pub name: String,
    #[serde(default)]
    pub target_hours: Option<f64>,
    #[serde(default)]
    pub boosted_hours: f64,
}

impl GameEntry {
    pub fn new(app_id: u32, name: impl Into<String>) -> Self {
        Self {
            app_id,
            name: name.into(),
            target_hours: None,
            boosted_hours: 0.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type")]
pub enum AccountStatus {
    Idle,
    Connecting,
    AwaitingSteamGuard { hint: String },
    Boosting,
    PausedForGame { app_id: u32, app_name: String },
    Reconnecting { attempt: u32, retry_in_secs: u64 },
    Error(String),
}

impl Default for AccountStatus {
    fn default() -> Self {
        AccountStatus::Idle
    }
}

impl AccountStatus {
    #[allow(dead_code)]
    pub fn label(&self) -> &str {
        match self {
            AccountStatus::Idle => "Stopped",
            AccountStatus::Connecting => "Connecting...",
            AccountStatus::AwaitingSteamGuard { .. } => "🛡️ Steam Guard Needed",
            AccountStatus::Boosting => "Boosting",
            AccountStatus::PausedForGame { .. } => "⏸️ Paused (In-Game)",
            AccountStatus::Reconnecting { .. } => "🔄 Reconnecting...",
            AccountStatus::Error(_) => "Error",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub id: u64,
    pub username: String,
    pub password: String,
    pub custom_title: String,
    pub games: Vec<GameEntry>,
    #[serde(default)]
    pub owned_games: Vec<GameEntry>,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub shared_secret: Option<String>,
    #[serde(default)]
    pub identity_secret: Option<String>,
    #[serde(default)]
    pub persona_state: PersonaState,
    #[serde(skip)]
    pub status: AccountStatus,
    pub hours_boosted: f64,
    #[serde(default)]
    pub afk_reply_custom: Option<String>,
    #[serde(default)]
    pub proxy: Option<String>,
    #[serde(default)]
    pub backup_proxy: Option<String>,
    #[serde(default)]
    pub game_preset_enabled: bool,
    #[serde(default)]
    pub preset_games: Vec<GameEntry>,
    #[serde(default = "default_preset_start")]
    pub preset_start_hour: u8,
    #[serde(default = "default_preset_end")]
    pub preset_end_hour: u8,
    #[serde(default)]
    pub steam_id: u64,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub persona_name: Option<String>,
    #[serde(default)]
    pub total_cards_earned: u64,
    #[serde(default)]
    pub total_gross_earned: f64,
    #[serde(default)]
    pub total_net_earned: f64,
    #[serde(default)]
    pub total_items_sold: u64,
    // --- Hesap Sağlık Denetleyici (v1.4.4) ---
    #[serde(default)]
    pub vac_banned: bool,
    #[serde(default)]
    pub trade_banned: bool,
    #[serde(default)]
    pub limited_account: bool,
    #[serde(default)]
    pub health_last_checked: Option<String>,
}

impl Account {
    pub fn new(id: u64) -> Self {
        Self {
            id,
            username: String::new(),
            password: String::new(),
            custom_title: String::from("Half-Life 3 (Beta)"),
            games: Vec::new(),
            owned_games: Vec::new(),
            refresh_token: None,
            shared_secret: None,
            identity_secret: None,
            persona_state: PersonaState::Online,
            status: AccountStatus::Idle,
            hours_boosted: 0.0,
            afk_reply_custom: None,
            proxy: None,
            backup_proxy: None,
            game_preset_enabled: false,
            preset_games: Vec::new(),
            preset_start_hour: default_preset_start(),
            preset_end_hour: default_preset_end(),
            steam_id: 0,
            avatar_url: None,
            persona_name: None,
            total_cards_earned: 0,
            total_gross_earned: 0.0,
            total_net_earned: 0.0,
            total_items_sold: 0,
            vac_banned: false,
            trade_banned: false,
            limited_account: false,
            health_last_checked: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default)]
    pub language: Language,
    #[serde(default)]
    pub autostart: bool,
    #[serde(default)]
    pub start_minimized: bool,
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    #[serde(default)]
    pub auto_start_boost_on_launch: bool,
    #[serde(default = "default_true")]
    pub auto_pause_game: bool,
    #[serde(default = "default_true")]
    pub encrypt_credentials: bool,
    #[serde(default)]
    pub enable_scheduler: bool,
    #[serde(default = "default_scheduler_start")]
    pub scheduler_start_hour: u8,
    #[serde(default = "default_scheduler_end")]
    pub scheduler_end_hour: u8,
    #[serde(default = "default_true")]
    pub afk_auto_reply: bool,
    #[serde(default = "default_afk_message")]
    pub afk_reply_message: String,
    #[serde(default = "default_cooldown_mins")]
    pub afk_cooldown_mins: u32,
    #[serde(default = "default_true")]
    pub card_drop_tracking: bool,

    // Yeni Gelişmiş Özellikler
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    #[serde(default = "default_true")]
    pub simultaneous_multi_game: bool,
    #[serde(default)]
    pub title_rotation: bool,
    #[serde(default = "default_rotation_interval")]
    pub title_rotation_interval_secs: u32,
    #[serde(default)]
    pub title_rotation_list: Vec<String>,
    #[serde(default)]
    pub auto_claim_free_games: bool,
    #[serde(default = "default_claim_interval")]
    pub auto_claim_interval_mins: u32,
    #[serde(default = "default_true")]
    pub inventory_tracking: bool,
    #[serde(default)]
    pub telegram_enabled: bool,
    #[serde(default)]
    pub telegram_bot_token: String,
    #[serde(default)]
    pub telegram_chat_id: String,
    #[serde(default = "default_true")]
    pub telegram_notify_cards: bool,
    #[serde(default = "default_true")]
    pub telegram_notify_afk: bool,
    #[serde(default = "default_true")]
    pub telegram_notify_status: bool,

    // --- Local (Android) device notifications ---
    #[serde(default = "default_true")]
    pub mobile_notify_drops: bool,
    #[serde(default = "default_true")]
    pub mobile_notify_errors: bool,
    #[serde(default)]
    pub mobile_notify_status: bool,

    #[serde(default = "default_true")]
    pub dev_debug_mode: bool,
    #[serde(default = "default_web_app_port")]
    pub web_app_port: u16,
    #[serde(default)]
    pub web_app_url: String,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default = "default_github_repo")]
    pub github_repo: String,
    #[serde(default)]
    pub theme_mode: ThemeMode,
    #[serde(default)]
    pub custom_colors: CustomThemeColors,
    #[serde(default = "default_true")]
    pub auto_switch_drops: bool,
    #[serde(default)]
    pub sell_strategy: SellStrategy,
    #[serde(default)]
    pub sell_custom_offset: f64,
    #[serde(default)]
    pub telegram_language: Language,
    #[serde(default)]
    pub auto_send_drops_to_main: bool,
    #[serde(default)]
    pub auto_send_all_items_to_main: bool,
    #[serde(default)]
    pub auto_send_main_steam_id: u64,
    #[serde(default)]
    pub auto_send_main_trade_url: String,
    #[serde(default = "default_true")]
    pub auto_ram_cleanup: bool,

    // --- Yeni Özellikler (v1.4.3) ---
    #[serde(default)]
    pub compact_mode: bool,
    #[serde(default)]
    pub always_on_top: bool,
    #[serde(default)]
    pub export_logs_on_exit: bool,
    #[serde(default)]
    pub keyboard_shortcuts_enabled: bool,

    // --- Sistem Özellikleri (v1.4.3) ---
    #[serde(default = "default_process_priority")]
    pub process_priority: String,
    #[serde(default)]
    pub prevent_sleep: bool,
    // --- Gece Düşük Performans Modu ---
    #[serde(default)]
    pub low_perf_night_enabled: bool,
    #[serde(default = "default_low_perf_start_min")]
    pub low_perf_start_min: u32,
    #[serde(default = "default_low_perf_end_min")]
    pub low_perf_end_min: u32,
    #[serde(default)]
    pub discord_webhook_url: String,
    #[serde(default = "default_true")]
    pub discord_notify_cards: bool,
    #[serde(default = "default_true")]
    pub discord_notify_errors: bool,
    #[serde(default = "default_true")]
    pub discord_notify_status: bool,

    // --- Yeni Sistem Özellikleri (v1.4.4) ---
    #[serde(default = "default_true")]
    pub disk_monitor_enabled: bool,
    #[serde(default)]
    pub price_history_enabled: bool,
    #[serde(default)]
    pub auto_sell_enabled: bool,
    #[serde(default = "default_auto_sell_threshold")]
    pub auto_sell_threshold: f64,
    #[serde(default = "default_true")]
    pub auto_sell_cards_only: bool,
    #[serde(default)]
    pub auto_sell_duplicates_only: bool,
    #[serde(default)]
    pub auto_sell_game_filter: String,
    #[serde(default = "default_auto_sell_daily_limit")]
    pub auto_sell_daily_limit: u32,
    #[serde(default = "default_true")]
    pub account_health_check_enabled: bool,
    #[serde(default = "default_telegram_card_template")]
    pub telegram_card_template: String,
    #[serde(default = "default_discord_card_template")]
    pub discord_card_template: String,
    // --- Trade Chunking, Whitelist/Blacklist & Duplicate Catcher ---
    #[serde(default = "default_trade_chunk_size")]
    pub trade_chunk_size: usize,
    #[serde(default = "default_trade_keep_min_copies")]
    pub trade_keep_min_copies: usize,
    #[serde(default)]
    pub locked_market_hash_names: Vec<String>,
    #[serde(default)]
    pub locked_asset_ids: Vec<String>,
    #[serde(default)]
    pub whitelist_enabled: bool,
    #[serde(default)]
    pub whitelist_market_hash_names: Vec<String>,
    // --- Startup Auto-Sync, Auto-Accept, Currency, Proxy Pool & Scheduled Automation ---
    #[serde(default = "default_true")]
    pub auto_refresh_inventories_on_launch: bool,
    #[serde(default = "default_startup_delay_secs")]
    pub startup_inventory_delay_secs: u64,
    #[serde(default = "default_startup_stagger_secs")]
    pub startup_inventory_stagger_secs: u64,
    #[serde(default)]
    pub display_currency: DisplayCurrency,
    #[serde(default)]
    pub auto_accept_incoming_gifts: bool,
    #[serde(default)]
    pub proxy_pool: Vec<String>,
    #[serde(default = "default_true")]
    pub proxy_failover_enabled: bool,
    #[serde(default)]
    pub steam_web_api_key: String,
    #[serde(default)]
    pub scheduled_consolidate_enabled: bool,
    #[serde(default = "default_sched_consolidate_hour")]
    pub scheduled_consolidate_hour: u8,
    #[serde(default)]
    pub scheduled_autosell_enabled: bool,
    #[serde(default = "default_sched_autosell_hour")]
    pub scheduled_autosell_hour: u8,

    // --- Uzaktan yönetim (SupBoost Mobile Connection) ---
    #[serde(default)]
    pub remote_enabled: bool,
    #[serde(default = "default_remote_port")]
    pub remote_port: u16,
    #[serde(default)]
    pub remote_allow_wan: bool,
    #[serde(default = "default_true")]
    pub remote_confirm_destructive: bool,
}

fn default_remote_port() -> u16 {
    8765
}

fn default_startup_delay_secs() -> u64 {
    30
}

fn default_startup_stagger_secs() -> u64 {
    12
}

fn default_sched_consolidate_hour() -> u8 {
    3
}

fn default_sched_autosell_hour() -> u8 {
    4
}

fn default_trade_chunk_size() -> usize {
    50
}

fn default_trade_keep_min_copies() -> usize {
    1
}

fn default_preset_start() -> u8 {
    22
}

fn default_preset_end() -> u8 {
    6
}

fn default_auto_sell_daily_limit() -> u32 {
    50
}

pub fn default_telegram_card_template() -> String {
    "🃏 Card Drop!\nAccount: {account}\nGame: {game}\nCard: {card}\nPrice: {price}\nTotal Profit: {total_profit}".to_string()
}

pub fn default_discord_card_template() -> String {
    "🃏 **{account}** dropped **{card}** in *{game}* ({price}) · Profit: {total_profit}".to_string()
}

pub fn format_notification_template(
    template: &str,
    account: &str,
    game: &str,
    card: &str,
    price: &str,
    total_profit: &str,
) -> String {
    template
        .replace("{account}", account)
        .replace("{game}", game)
        .replace("{card}", card)
        .replace("{price}", price)
        .replace("{total_profit}", total_profit)
}

fn default_github_repo() -> String {
    "supreaxd/SteamHourBooster".to_string()
}

fn default_process_priority() -> String {
    "Normal".to_string()
}

fn default_auto_sell_threshold() -> f64 {
    0.05
}

fn default_web_app_port() -> u16 {
    8080
}

fn default_true() -> bool {
    true
}

fn default_ui_scale() -> f32 {
    1.0
}

fn default_rotation_interval() -> u32 {
    60
}

fn default_claim_interval() -> u32 {
    120
}

fn default_afk_message() -> String {
    "Currently boosting hours, will reply when available.".to_string()
}

fn default_cooldown_mins() -> u32 {
    30
}

fn default_scheduler_start() -> u8 {
    2
}

fn default_scheduler_end() -> u8 {
    9
}

fn default_low_perf_start_min() -> u32 {
    23 * 60
}

fn default_low_perf_end_min() -> u32 {
    8 * 60
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: Language::English,
            autostart: false,
            start_minimized: false,
            minimize_to_tray: true,
            auto_start_boost_on_launch: false,
            auto_pause_game: true,
            encrypt_credentials: true,
            enable_scheduler: false,
            scheduler_start_hour: 2,
            scheduler_end_hour: 9,
            afk_auto_reply: true,
            afk_reply_message: default_afk_message(),
            afk_cooldown_mins: 30,
            card_drop_tracking: true,
            ui_scale: 1.0,
            simultaneous_multi_game: true,
            title_rotation: false,
            title_rotation_interval_secs: 60,
            title_rotation_list: vec![
                "Half-Life 3 (Beta)".into(),
                "Total Boosted: {hours}h".into(),
                "⚡ SteamBooster Active".into(),
            ],
            auto_claim_free_games: false,
            auto_claim_interval_mins: 120,
            inventory_tracking: true,
            telegram_enabled: false,
            telegram_bot_token: String::new(),
            telegram_chat_id: String::new(),
            telegram_notify_cards: true,
            telegram_notify_afk: true,
            telegram_notify_status: true,
            mobile_notify_drops: true,
            mobile_notify_errors: true,
            mobile_notify_status: false,
            dev_debug_mode: true,
            web_app_port: 8080,
            web_app_url: String::new(),
            auto_check_updates: true,
            github_repo: default_github_repo(),
            theme_mode: ThemeMode::Dark,
            custom_colors: CustomThemeColors::default(),
            auto_switch_drops: true,
            sell_strategy: SellStrategy::Undercut,
            sell_custom_offset: -0.02,
            telegram_language: Language::English,
            auto_send_drops_to_main: false,
            auto_send_all_items_to_main: false,
            auto_send_main_steam_id: 0,
            auto_send_main_trade_url: String::new(),
            auto_ram_cleanup: true,
            compact_mode: false,
            always_on_top: false,
            export_logs_on_exit: false,
            keyboard_shortcuts_enabled: true,
            process_priority: default_process_priority(),
            prevent_sleep: false,
            low_perf_night_enabled: false,
            low_perf_start_min: default_low_perf_start_min(),
            low_perf_end_min: default_low_perf_end_min(),
            discord_webhook_url: String::new(),
            discord_notify_cards: true,
            discord_notify_errors: true,
            discord_notify_status: true,
            disk_monitor_enabled: true,
            price_history_enabled: true,
            auto_sell_enabled: false,
            auto_sell_threshold: default_auto_sell_threshold(),
            auto_sell_cards_only: true,
            auto_sell_duplicates_only: false,
            auto_sell_game_filter: String::new(),
            auto_sell_daily_limit: default_auto_sell_daily_limit(),
            account_health_check_enabled: true,
            telegram_card_template: default_telegram_card_template(),
            discord_card_template: default_discord_card_template(),
            trade_chunk_size: default_trade_chunk_size(),
            trade_keep_min_copies: default_trade_keep_min_copies(),
            locked_market_hash_names: Vec::new(),
            locked_asset_ids: Vec::new(),
            whitelist_enabled: false,
            whitelist_market_hash_names: Vec::new(),
            auto_refresh_inventories_on_launch: true,
            startup_inventory_delay_secs: default_startup_delay_secs(),
            startup_inventory_stagger_secs: default_startup_stagger_secs(),
            display_currency: DisplayCurrency::Usd,
            auto_accept_incoming_gifts: false,
            proxy_pool: Vec::new(),
            proxy_failover_enabled: true,
            steam_web_api_key: String::new(),
            scheduled_consolidate_enabled: false,
            scheduled_consolidate_hour: default_sched_consolidate_hour(),
            scheduled_autosell_enabled: false,
            scheduled_autosell_hour: default_sched_autosell_hour(),
            remote_enabled: false,
            remote_port: default_remote_port(),
            remote_allow_wan: false,
            remote_confirm_destructive: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TradeHistoryEntry {
    pub timestamp: String,
    pub source_username: String,
    pub target_username: String,
    pub item_count: usize,
    pub status: String,
    pub message: String,
}

static TRADE_HISTORY: OnceLock<Mutex<Vec<TradeHistoryEntry>>> = OnceLock::new();

fn trade_history_store() -> &'static Mutex<Vec<TradeHistoryEntry>> {
    TRADE_HISTORY.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn record_trade_history(entry: TradeHistoryEntry) {
    if let Ok(mut list) = trade_history_store().lock() {
        list.push(entry);
        if list.len() > 150 {
            let drain = list.len() - 150;
            list.drain(0..drain);
        }
    }
}

pub fn get_trade_history() -> Vec<TradeHistoryEntry> {
    trade_history_store()
        .lock()
        .map(|l| l.clone())
        .unwrap_or_default()
}

pub fn clear_trade_history() {
    if let Ok(mut list) = trade_history_store().lock() {
        list.clear();
    }
}

#[derive(Debug, Serialize, Deserialize, Default)]
pub struct AppConfig {
    pub accounts: Vec<Account>,
    #[serde(default)]
    pub settings: AppSettings,
    #[serde(default)]
    pub trade_history: Vec<TradeHistoryEntry>,
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        let base_dir = crate::paths::ensure_config_dir();
        base_dir.join("booster_config.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();

        if path.exists() {
            match std::fs::read_to_string(&path) {
                Ok(content) => match serde_json::from_str::<AppConfig>(&content) {
                    Ok(mut config) => {
                        // ?ifrelenmi? verileri yerel anahtar dosyas?yla ??z
                        for acc in &mut config.accounts {
                            acc.password = decrypt_string(&acc.password);
                            if let Some(ref t) = acc.refresh_token {
                                acc.refresh_token = Some(decrypt_string(t));
                            }
                            if let Some(ref s) = acc.shared_secret {
                                acc.shared_secret = Some(decrypt_string(s));
                            }
                            if let Some(ref s) = acc.identity_secret {
                                acc.identity_secret = Some(decrypt_string(s));
                            }
                        }
                        update_global_settings(&config.settings);
                        if !config.trade_history.is_empty() {
                            if let Ok(mut th) = trade_history_store().lock() {
                                if th.is_empty() {
                                    *th = config.trade_history.clone();
                                }
                            }
                        }
                        crate::logger::log_info(&format!(
                            "Loaded configuration from {} ({} account(s)).",
                            path.display(),
                            config.accounts.len()
                        ));
                        return config;
                    }
                    Err(error) => {
                        crate::logger::log_error(&format!(
                            "Configuration at {} is not valid JSON: {error}",
                            path.display()
                        ));
                    }
                },
                Err(error) => {
                    crate::logger::log_error(&format!(
                        "Configuration at {} could not be read: {error}",
                        path.display()
                    ));
                }
            }
        } else {
            crate::logger::log_warn(&format!(
                "No configuration file at {}; starting with defaults.",
                path.display()
            ));
        }
        let def = Self::default();
        update_global_settings(&def.settings);
        def
    }

    pub fn save(&self) {
        update_global_settings(&self.settings);
        let path = Self::config_path();

        // Mevcut config'in yedeğini al (.bak)
        if path.exists() {
            let bak_path = path.with_extension("bak");
            let _ = std::fs::copy(&path, &bak_path);
        }

        let mut to_save = AppConfig {
            accounts: self.accounts.clone(),
            settings: self.settings.clone(),
            trade_history: get_trade_history(),
        };

        to_save.settings.encrypt_credentials = true;

        // Yerel anahtar dosyas? ?ifrelemesi her zaman aktif ve zorunlu
        for acc in &mut to_save.accounts {
            if !acc.password.is_empty() {
                acc.password = encrypt_string(&acc.password);
            }
            if let Some(ref t) = acc.refresh_token {
                acc.refresh_token = Some(encrypt_string(t));
            }
            if let Some(ref s) = acc.shared_secret {
                acc.shared_secret = Some(encrypt_string(s));
            }
            if let Some(ref s) = acc.identity_secret {
                acc.identity_secret = Some(encrypt_string(s));
            }
        }

        if let Ok(json) = serde_json::to_string_pretty(&to_save) {
            let _ = std::fs::write(path, json);
        }
    }

    /// Yapılandırmayı dışarı aktar (şifresiz ham JSON, yedekleme için)
    pub fn export_config(path: &std::path::Path) -> Result<(), String> {
        let src = Self::config_path();
        if !src.exists() {
            return Err("Yedeklenecek yapılandırma dosyası bulunamadı.".to_string());
        }
        std::fs::copy(src, path)
            .map(|_| ())
            .map_err(|e| format!("Dışa aktarma hatası: {}", e))
    }

    /// Yapılandırmayı içeri aktar (şifreli JSON, mevcut configin üzerine yazar)
    pub fn import_config(path: &std::path::Path) -> Result<(), String> {
        if !path.exists() {
            return Err("İçe aktarılacak dosya bulunamadı.".to_string());
        }
        let content =
            std::fs::read_to_string(path).map_err(|e| format!("Dosya okunamadı: {}", e))?;

        // Geçerli mi kontrol et
        let _: AppConfig = serde_json::from_str(&content)
            .map_err(|e| format!("Geçersiz yapılandırma dosyası: {}", e))?;

        std::fs::write(Self::config_path(), content)
            .map(|_| ())
            .map_err(|e| format!("İçe aktarma hatası: {}", e))
    }

    /// Yedek dosyasını geri yükle (.bak)
    pub fn restore_backup() -> Result<(), String> {
        let path = Self::config_path();
        let bak_path = path.with_extension("bak");
        if !bak_path.exists() {
            return Err("Yedek dosya (.bak) bulunamadı.".to_string());
        }
        std::fs::copy(&bak_path, &path)
            .map(|_| ())
            .map_err(|e| format!("Yedek geri yüklenemedi: {}", e))
    }
}

/// Hesap listesini CSV olarak dışa aktar (şifre hariç)
pub fn export_accounts_csv(path: &std::path::Path) -> Result<(), String> {
    let config = AppConfig::load();
    let mut csv = String::from("id,username,games,hours_boosted,steam_id,status,total_cards_earned,total_gross_earned,total_net_earned,total_items_sold\n");
    for acc in &config.accounts {
        csv.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{}\n",
            acc.id,
            acc.username,
            acc.games.len(),
            acc.hours_boosted,
            acc.steam_id,
            match acc.status {
                AccountStatus::Boosting => "Boosting",
                AccountStatus::Idle => "Idle",
                AccountStatus::Error(_) => "Error",
                AccountStatus::Connecting => "Connecting",
                AccountStatus::AwaitingSteamGuard { .. } => "AwaitingGuard",
                AccountStatus::PausedForGame { .. } => "PausedForGame",
                AccountStatus::Reconnecting { .. } => "Reconnecting",
            },
            acc.total_cards_earned,
            acc.total_gross_earned,
            acc.total_net_earned,
            acc.total_items_sold,
        ));
    }
    std::fs::write(path, csv)
        .map(|_| ())
        .map_err(|e| format!("CSV dışa aktarma hatası: {}", e))
}
