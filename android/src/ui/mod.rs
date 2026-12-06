#![allow(dead_code)]

//! Phone dashboard: a compressed, responsive version of the desktop UI.
//!
//! Design rules for the small screen:
//! - every row uses `horizontal_wrapped`, so nothing is pushed off-screen;
//! - cards are collapsible to a single header row;
//! - the bottom bar switches between Dashboard / Drops / Inventory / Trade /
//!   Settings, and the settings page keeps the desktop theme editor.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, Rect, RichText, Stroke, Vec2};
use supbooster_core::data::{
    AppSettings, CustomThemeColors, DisplayCurrency, GameEntry, InventoryItem, PersonaState,
    SellStrategy, ThemeMode,
};
use supbooster_core::i18n::{get_strings, Language, Strings};
use supbooster_core::qr_auth::{QrAuthManager, QrAuthStatus};
use supbooster_core::trade_rules::{
    collect_duplicates_across_accounts, is_item_allowed_for_trade, summarize_badge_sets_and_gems,
};

use crate::ServiceController;

mod icons;
mod pc;
mod theme;

use icons::Icon;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Tab {
    Dashboard,
    Drops,
    Inventory,
    Trade,
    Accounts,
    Logs,
    Bot,
    Pc,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TradeSubTab {
    Consolidate,
    Balance,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LogFilter {
    All,
    Info,
    Success,
    Warn,
    Error,
}

#[derive(Clone, Copy)]
enum Preset {
    Nord,
    Dracula,
    Solarized,
    Default,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InventoryFilter {
    All,
    Cards,
    Marketable,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DropsFilter {
    All,
    Queued,
    Pending,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InventorySort {
    GameAsc,
    NameAsc,
    PriceDesc,
    PriceAsc,
    AmountDesc,
}

struct AccountDraft {
    id: u64,
    custom_title: String,
    persona_state: PersonaState,
    games: Vec<GameEntry>,
    proxy: String,
    backup_proxy: String,
    preset_enabled: bool,
    preset_start: u8,
    preset_end: u8,
    shared_secret: String,
    identity_secret: String,
    afk_reply: String,
    dirty: bool,
}

#[derive(Clone, Copy)]
enum Action {
    Start,
    Stop,
    Restart,
    StartAll,
    StopAll,
    Import,
    RefreshInventory,
    ScanDrops,
    Battery,
    ProbeCm,
    ProbeHttps,
    ClearLog,
    Export,
    TelegramTest,
    ClaimFreeGames,
    ExportCardDropsCsv,
    ExportAccountsCsv,
}

type ThemeSignature = (ThemeMode, [u8; 3], [u8; 3], [u8; 3], bool);

pub struct App {
    controller: Option<ServiceController>,
    status_bar_dp: f32,
    tab: Tab,
    nav_expanded: bool,
    settings: AppSettings,
    settings_rev: u64,
    settings_dirty: bool,
    settings_dirty_at: Option<Instant>,
    last_theme: Option<ThemeSignature>,
    probe_text: String,
    log: Arc<Mutex<Vec<String>>>,
    selected_account: Option<u64>,
    detail_draft: Option<AccountDraft>,
    detail_search: String,
    inventory_account: Option<u64>,
    drops_account: Option<u64>,
    drops_filter: DropsFilter,
    inventory_search: String,
    inventory_game: Option<String>,
    inventory_filter: InventoryFilter,
    inventory_sort: InventorySort,
    store_search: String,
    store_results: Arc<Mutex<Vec<(u32, String)>>>,
    store_searching: Arc<AtomicBool>,
    manual_appid: String,
    manual_name: String,
    add_open: bool,
    add_username: String,
    add_password: String,
    add_secret: String,
    add_title: String,
    qr: Option<supbooster_core::qr_auth::QrAuthManager>,
    qr_handled: bool,
    guard_code: String,
    delete_confirm: bool,
    store_target: Option<u64>,
    main_steam_id_text: String,
    proxy_pool_text: String,
    inventory_history: Option<String>,
    sell_confirm: bool,
    listing_cancel_confirm: Option<String>,
    trade_subtab: TradeSubTab,
    trade_target: Option<u64>,
    trade_sources: BTreeSet<u64>,
    trade_cards_only: bool,
    trade_url_text: String,
    log_filter: LogFilter,
    log_search: String,
    dashboard_game_filter: String,
    inventory_selected: BTreeSet<String>,
    inventory_sell_strategy: SellStrategy,
    inventory_sell_offset: f64,
    inventory_sell_confirm: bool,
    delete_confirm_account: Option<u64>,
    pc_view: pc::PcView,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, controller: Option<ServiceController>) -> Self {
        let mut settings = crate::load_settings();
        // HyperGlass relies on a desktop compositor. On the phone it was an
        // opaque approximation that only added a broken theme option, so it is
        // migrated to the normal dark theme.
        if settings.theme_mode == ThemeMode::HyperGlass {
            settings.theme_mode = ThemeMode::Dark;
        }
        theme::apply(&cc.egui_ctx, settings.theme_mode, &settings.custom_colors);
        let initial_log = get_strings(settings.language)
            .pick(
                "Ready. Service status refreshes every second.",
                "Hazır. Servis durumu her saniye yenilenir.",
                "Готово. Статус сервиса обновляется каждую секунду.",
            )
            .to_string();
        let main_steam_id_text = if settings.auto_send_main_steam_id > 0 {
            settings.auto_send_main_steam_id.to_string()
        } else {
            String::new()
        };
        let proxy_pool_text = settings.proxy_pool.join("\n");
        let trade_url_text = settings.auto_send_main_trade_url.clone();
        let initial_sell_strategy = settings.sell_strategy;
        let initial_sell_offset = settings.sell_custom_offset;

        // MainActivity publishes the status bar height before the first frame,
        // so no JNI round trip is needed while the UI thread is starting up.
        let status_bar_dp = crate::status_bar_inset_dp();

        Self {
            controller,
            status_bar_dp,
            tab: Tab::Dashboard,
            nav_expanded: false,
            settings,
            settings_rev: {
                #[cfg(target_os = "android")]
                {
                    crate::remote::settings_rev()
                }
                #[cfg(not(target_os = "android"))]
                {
                    0
                }
            },
            settings_dirty: false,
            settings_dirty_at: None,
            last_theme: None,
            probe_text: String::new(),
            log: Arc::new(Mutex::new(vec![initial_log])),
            selected_account: None,
            detail_draft: None,
            detail_search: String::new(),
            inventory_account: None,
            drops_account: None,
            drops_filter: DropsFilter::All,
            inventory_search: String::new(),
            inventory_game: None,
            inventory_filter: InventoryFilter::All,
            inventory_sort: InventorySort::GameAsc,
            store_search: String::new(),
            store_results: Arc::new(Mutex::new(Vec::new())),
            store_searching: Arc::new(AtomicBool::new(false)),
            manual_appid: String::new(),
            manual_name: String::new(),
            add_open: false,
            add_username: String::new(),
            add_password: String::new(),
            add_secret: String::new(),
            add_title: String::new(),
            qr: None,
            qr_handled: false,
            guard_code: String::new(),
            delete_confirm: false,
            store_target: None,
            main_steam_id_text,
            proxy_pool_text,
            inventory_history: None,
            sell_confirm: false,
            listing_cancel_confirm: None,
            trade_subtab: TradeSubTab::Consolidate,
            trade_target: None,
            trade_sources: BTreeSet::new(),
            trade_cards_only: false,
            trade_url_text,
            log_filter: LogFilter::All,
            log_search: String::new(),
            dashboard_game_filter: String::new(),
            inventory_selected: BTreeSet::new(),
            inventory_sell_strategy: initial_sell_strategy,
            inventory_sell_offset: initial_sell_offset,
            inventory_sell_confirm: false,
            delete_confirm_account: None,
            pc_view: pc::PcView::new(),
        }
    }

    fn mark_dirty(&mut self) {
        self.settings_dirty = true;
        self.settings_dirty_at = Some(Instant::now());
    }

    fn open_account(&mut self, id: u64) {
        let Some(detail) = crate::account_detail(id) else {
            return;
        };
        self.detail_draft = Some(AccountDraft {
            id,
            custom_title: detail.custom_title,
            persona_state: detail.persona_state,
            games: detail.games,
            proxy: detail.proxy,
            backup_proxy: detail.backup_proxy,
            preset_enabled: detail.preset_enabled,
            preset_start: detail.preset_start_hour,
            preset_end: detail.preset_end_hour,
            shared_secret: detail.shared_secret,
            identity_secret: detail.identity_secret,
            afk_reply: detail.afk_reply_custom,
            dirty: false,
        });
        self.detail_search.clear();
        self.store_search.clear();
        self.manual_appid.clear();
        self.manual_name.clear();
        self.guard_code.clear();
        self.delete_confirm = false;
        if let Ok(mut results) = self.store_results.lock() {
            results.clear();
        }
        self.selected_account = Some(id);
    }

    fn run_action(&mut self, action: Action, ctx: &egui::Context) {
        let strings = get_strings(self.settings.language);
        match action {
            Action::Start => {
                if let Some(controller) = &self.controller {
                    match controller.start() {
                        Ok(()) => push_log(
                            &self.log,
                            strings.pick(
                                "Service started.",
                                "Servis başlatıldı.",
                                "Сервис запущен.",
                            ),
                        ),
                        Err(error) => push_log(
                            &self.log,
                            format!(
                                "{}{error}",
                                strings.pick(
                                    "Start error: ",
                                    "Başlatma hatası: ",
                                    "Ошибка запуска: "
                                )
                            ),
                        ),
                    }
                }
            }
            Action::Stop => {
                if let Some(controller) = &self.controller {
                    match controller.stop() {
                        Ok(()) => push_log(
                            &self.log,
                            strings.pick(
                                "Service stopped.",
                                "Servis durduruldu.",
                                "Сервис остановлен.",
                            ),
                        ),
                        Err(error) => push_log(
                            &self.log,
                            format!(
                                "{}{error}",
                                strings.pick(
                                    "Stop error: ",
                                    "Durdurma hatası: ",
                                    "Ошибка остановки: "
                                )
                            ),
                        ),
                    }
                }
            }
            Action::Restart => {
                crate::restart_worker();
                push_log(
                    &self.log,
                    strings.pick(
                        "Restarting service...",
                        "Servis yeniden başlatılıyor...",
                        "Перезапуск сервиса...",
                    ),
                );
            }
            Action::StartAll => {
                let ids: Vec<u64> = crate::account_views()
                    .iter()
                    .map(|account| account.id)
                    .collect();
                let mut started = 0usize;
                for id in ids {
                    if crate::start_account(id).is_ok() {
                        started += 1;
                    }
                }
                push_log(
                    &self.log,
                    format!(
                        "{} {started}",
                        strings.pick(
                            "Started accounts:",
                            "Başlatılan hesaplar:",
                            "Запущено аккаунтов:"
                        )
                    ),
                );
            }
            Action::StopAll => {
                let ids: Vec<u64> = crate::account_views()
                    .iter()
                    .map(|account| account.id)
                    .collect();
                let mut stopped = 0usize;
                for id in ids {
                    if crate::stop_account(id).is_ok() {
                        stopped += 1;
                    }
                }
                push_log(
                    &self.log,
                    format!(
                        "{} {stopped}",
                        strings.pick(
                            "Stopped accounts:",
                            "Durdurulan hesaplar:",
                            "Остановлено аккаунтов:"
                        )
                    ),
                );
            }
            Action::Import => {
                if let Some(controller) = &self.controller {
                    match controller.import_config() {
                        Ok(()) => push_log(
                            &self.log,
                            strings.pick(
                                "File picker opened.",
                                "Dosya seçici açıldı.",
                                "Открыт выбор файла.",
                            ),
                        ),
                        Err(error) => push_log(
                            &self.log,
                            format!(
                                "{}{error}",
                                strings.pick(
                                    "Import error: ",
                                    "İçe aktarma hatası: ",
                                    "Ошибка импорта: "
                                )
                            ),
                        ),
                    }
                }
            }
            Action::RefreshInventory => {
                crate::refresh_inventory();
                push_log(
                    &self.log,
                    strings.pick(
                        "Inventory refresh started.",
                        "Envanter yenilemesi başlatıldı.",
                        "Обновление инвентаря запущено.",
                    ),
                );
            }
            Action::ScanDrops => {
                crate::scan_active_drops();
                push_log(
                    &self.log,
                    strings.pick(
                        "Drop scan started.",
                        "Drop taraması başlatıldı.",
                        "Сканирование дропов запущено.",
                    ),
                );
            }
            Action::Battery => {
                if let Some(controller) = &self.controller {
                    if let Err(error) = controller.battery_settings() {
                        push_log(
                            &self.log,
                            format!(
                                "{}{error}",
                                strings.pick(
                                    "Could not open battery settings: ",
                                    "Pil ayarları açılamadı: ",
                                    "Не удалось открыть настройки батареи: "
                                )
                            ),
                        );
                    }
                }
            }
            Action::ProbeCm => self.run_probe(ctx, "CM", supbooster_core::steam_cm_probe),
            Action::ProbeHttps => self.run_probe(ctx, "HTTPS", supbooster_core::https_probe),
            Action::ClearLog => {
                self.log.lock().unwrap().clear();
            }
            Action::Export => {
                if let Some(controller) = &self.controller {
                    match controller.export_config() {
                        Ok(()) => push_log(
                            &self.log,
                            strings.pick(
                                "Export picker opened.",
                                "Dışa aktarma penceresi açıldı.",
                                "Открыт выбор для экспорта.",
                            ),
                        ),
                        Err(error) => push_log(&self.log, error),
                    }
                }
            }
            Action::TelegramTest => {
                crate::send_telegram_test();
                push_log(
                    &self.log,
                    strings.pick(
                        "Telegram test message sent (check the saved token and chat id).",
                        "Telegram test mesajı gönderildi (token ve chat ID'yi kontrol edin).",
                        "Тестовое сообщение Telegram отправлено.",
                    ),
                );
            }
            Action::ClaimFreeGames => {
                crate::claim_free_games();
                push_log(
                    &self.log,
                    strings.pick(
                        "Scanning free games...",
                        "Ücretsiz oyunlar taranıyor...",
                        "Поиск бесплатных игр...",
                    ),
                );
            }
            Action::ExportCardDropsCsv => {
                let content = crate::card_drops_csv();
                let result = self
                    .controller
                    .as_ref()
                    .ok_or_else(|| "Controller unavailable".to_string())
                    .and_then(|controller| {
                        controller.export_text("supboost-card-drops.csv", &content)
                    });
                match result {
                    Ok(()) => push_log(
                        &self.log,
                        strings.pick(
                            "Card drops CSV export opened.",
                            "Kart düşüşleri CSV dışa aktarma açıldı.",
                            "Экспорт CSV открыт.",
                        ),
                    ),
                    Err(error) => push_log(&self.log, error),
                }
            }
            Action::ExportAccountsCsv => {
                let content = crate::accounts_csv();
                let result = self
                    .controller
                    .as_ref()
                    .ok_or_else(|| "Controller unavailable".to_string())
                    .and_then(|controller| {
                        controller.export_text("supboost-accounts.csv", &content)
                    });
                match result {
                    Ok(()) => push_log(
                        &self.log,
                        strings.pick(
                            "Accounts CSV export opened.",
                            "Hesaplar CSV dışa aktarma açıldı.",
                            "Экспорт CSV аккаунтов открыт.",
                        ),
                    ),
                    Err(error) => push_log(&self.log, error),
                }
            }
        }
    }

    fn run_probe<F>(&self, ctx: &egui::Context, label: &'static str, probe: F)
    where
        F: FnOnce() -> Result<String, String> + Send + 'static,
    {
        let strings = get_strings(self.settings.language);
        let running = strings.pick("running...", "çalışıyor...", "выполняется...");
        let ok = strings.pick("OK", "OK", "OK");
        let failed = strings.pick("ERROR", "HATA", "ОШИБКА");
        push_log(&self.log, format!("{label}: {running}"));
        let log = Arc::clone(&self.log);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let line = match probe() {
                Ok(value) => format!("{label}: {ok} — {value}"),
                Err(error) => format!("{label}: {failed} — {error}"),
            };
            push_log(&log, line);
            ctx.request_repaint();
        });
    }

    fn top_bar(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let accent = accent(ui);
        let status = crate::service_status();
        let status_color = status_color(ui, &status);

        ui.horizontal_wrapped(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::hover());
            ui.painter().circle_filled(rect.center(), 15.0, accent);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "S",
                egui::FontId::proportional(16.0),
                Color32::WHITE,
            );

            ui.vertical(|ui| {
                ui.label(RichText::new("SupBoost").size(16.0).strong());
                ui.label(
                    RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                        .size(10.0)
                        .color(muted(ui)),
                );
            });

            ui.add_space(2.0);
            pill(ui, &localize_status(strings, &status), status_color);
        });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if action_button(
                ui,
                strings.pick("Start", "Başlat", "Старт"),
                theme::success(ui),
            ) {
                self.run_action(Action::Start, ui.ctx());
            }
            if action_button(
                ui,
                strings.pick("Stop", "Durdur", "Стоп"),
                theme::danger(ui),
            ) {
                self.run_action(Action::Stop, ui.ctx());
            }
            if action_button(
                ui,
                strings.pick("Restart", "Yeniden başlat", "Перезапуск"),
                accent,
            ) {
                self.run_action(Action::Restart, ui.ctx());
            }
            if action_button(ui, strings.pick("Import", "İçe aktar", "Импорт"), accent) {
                self.run_action(Action::Import, ui.ctx());
            }
            if icons::button(
                ui,
                Icon::Plus,
                strings.pick("Add game / account", "Oyun / hesap ekle", "Игра / аккаунт"),
                accent,
            ) {
                self.tab = Tab::Accounts;
                self.selected_account = None;
            }
            if icons::button(
                ui,
                Icon::Store,
                strings.pick("Game search", "Oyun ara", "Поиск игр"),
                accent,
            ) {
                self.tab = Tab::Accounts;
                self.selected_account = None;
                ui.ctx().data_mut(|data| {
                    data.insert_temp(egui::Id::new(("supboost.section", "game_search")), true)
                });
            }
        });
    }

    fn bottom_nav(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let accent = accent(ui);
        let idle = muted(ui);
        let entries = [
            (
                Tab::Dashboard,
                Icon::Dashboard,
                strings.pick("Panel", "Panel", "Панель"),
            ),
            (
                Tab::Drops,
                Icon::Drop,
                strings.pick("Drops", "Drop", "Дропы"),
            ),
            (
                Tab::Inventory,
                Icon::Box,
                strings.pick("Items", "Envanter", "Инвент."),
            ),
            (
                Tab::Trade,
                Icon::Trade,
                strings.pick("Trade", "Ticaret", "Трейд"),
            ),
            (
                Tab::Accounts,
                Icon::Users,
                strings.pick("Accounts", "Hesaplar", "Аккаунты"),
            ),
            (
                Tab::Logs,
                Icon::Wrench,
                strings.pick("Logs", "Loglar", "Логи"),
            ),
            (Tab::Bot, Icon::Send, strings.pick("Bot", "Bot", "Бот")),
            (Tab::Pc, Icon::Link, strings.pick("PC", "PC", "ПК")),
            (
                Tab::Settings,
                Icon::Settings,
                strings.pick("Settings", "Ayarlar", "Настройки"),
            ),
        ];

        // A floating dock: inset from the screen edges, rounded, with a soft
        // shadow, so the navigation reads as a card hovering over the content.
        let side = 10.0;
        let dock_width = (ui.available_width() - side * 2.0).max(1.0);

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(side);
            egui::Frame::none()
                .fill(theme::dock_fill(ui))
                .stroke(egui::Stroke::new(1.0, theme::dock_border(ui)))
                .rounding(egui::Rounding::same(theme::RADIUS_DOCK))
                .shadow(egui::epaint::Shadow {
                    offset: egui::vec2(0.0, 6.0),
                    blur: 22.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(if ui.visuals().dark_mode {
                        110
                    } else {
                        45
                    }),
                })
                .inner_margin(egui::Margin::symmetric(6.0, 6.0))
                .show(ui, |ui| {
                    ui.set_width((dock_width - 12.0).max(1.0));
                    ui.spacing_mut().item_spacing.x = 2.0;
                    ui.spacing_mut().item_spacing.y = 2.0;
                    // The dock is built inside a horizontal parent, so reset the
                    // layout: rows must stack vertically, not run off to the
                    // right when the tab grid is expanded.
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        // Soft 0.3 s height/fade transition between the compact
                        // row and the 3x3 grid.
                        let t = ui.ctx().animate_bool_with_time(
                            egui::Id::new("supboost_dock_expand"),
                            self.nav_expanded,
                            0.3,
                        );
                        let row_gap = ui.spacing().item_spacing.y;
                        let collapsed_h = theme::TOUCH_MIN;
                        let expanded_h =
                            16.0 + 2.0 + 3.0 * theme::TOUCH_MIN + 2.0 * row_gap;
                        let inner_h = collapsed_h + (expanded_h - collapsed_h) * t;
                        let area = ui
                            .allocate_exact_size(
                                egui::vec2(ui.available_width(), inner_h),
                                egui::Sense::hover(),
                            )
                            .0;

                        if t < 1.0 {
                            let mut child = ui.new_child(
                                egui::UiBuilder::new()
                                    .id_salt("dock_collapsed")
                                    .max_rect(area)
                                    .layout(egui::Layout::top_down(egui::Align::Min)),
                            );
                            child.set_clip_rect(child.clip_rect().intersect(area));
                            // Fade the compact row out quickly so the two
                            // layouts do not visibly overlap mid-transition.
                            child.multiply_opacity((1.0 - t * 2.5).clamp(0.0, 1.0));
                            self.dock_collapsed(
                                &mut child,
                                &entries,
                                strings,
                                accent,
                                idle,
                                !self.nav_expanded,
                            );
                        }
                        if t > 0.0 {
                            let reveal = egui::Rect::from_min_size(
                                area.min,
                                egui::vec2(area.width(), expanded_h * t),
                            );
                            let mut child = ui.new_child(
                                egui::UiBuilder::new()
                                    .id_salt("dock_expanded")
                                    .max_rect(area)
                                    .layout(egui::Layout::top_down(egui::Align::Min)),
                            );
                            child.set_clip_rect(child.clip_rect().intersect(reveal));
                            child.multiply_opacity((t * 1.6).clamp(0.0, 1.0));
                            self.dock_expanded(
                                &mut child,
                                &entries,
                                strings,
                                accent,
                                idle,
                                self.nav_expanded,
                            );
                        }
                    });
                });
        });

        // The system navigation bar already insets the window; keep only a
        // small gap so the dock still floats above it.
        ui.add_space(10.0);
    }

    fn dock_collapsed(
        &mut self,
        ui: &mut egui::Ui,
        entries: &[(Tab, Icon, &str)],
        strings: &Strings,
        accent: Color32,
        idle: Color32,
        interactive: bool,
    ) {
        // Collapsed: the four most-used tabs stay pinned, plus one button
        // that opens the full grid.
        let primary = [Tab::Dashboard, Tab::Drops, Tab::Inventory, Tab::Accounts];
        let spacing = ui.spacing().item_spacing.x;
        let cols = 5.0;
        let width = ((ui.available_width() - spacing * (cols - 1.0)) / cols).max(1.0);
        ui.horizontal(|ui| {
            for (tab, icon_kind, label) in
                entries.iter().filter(|(tab, _, _)| primary.contains(tab))
            {
                let response = icons::nav_button(
                    ui,
                    width,
                    theme::TOUCH_MIN,
                    *icon_kind,
                    label,
                    self.tab == *tab,
                    accent,
                    idle,
                );
                if response.clicked() && interactive {
                    self.tab = *tab;
                }
            }
            let response = icons::nav_button(
                ui,
                width,
                theme::TOUCH_MIN,
                Icon::ChevronUp,
                strings.pick("All", "Tümü", "Все"),
                false,
                accent,
                idle,
            );
            if response.clicked() && interactive {
                self.nav_expanded = true;
            }
        });
    }

    fn dock_expanded(
        &mut self,
        ui: &mut egui::Ui,
        entries: &[(Tab, Icon, &str)],
        strings: &Strings,
        accent: Color32,
        idle: Color32,
        interactive: bool,
    ) {
        // A thin collapse strip keeps the full grid one tap away while
        // giving the content more room again.
        let (rect, response) = ui
            .allocate_exact_size(egui::vec2(ui.available_width(), 16.0), egui::Sense::click());
        let color = if response.hovered() { accent } else { idle };
        let text = strings.pick("Hide tabs", "Sekmeleri gizle", "Скрыть вкладки");
        let font = egui::FontId::proportional(9.5);
        let galley = ui.fonts(|fonts| fonts.layout_no_wrap(text.to_owned(), font, color));
        let total = 13.0 + 4.0 + galley.size().x;
        let left = rect.center().x - total * 0.5;
        let icon_rect = egui::Rect::from_min_size(
            egui::pos2(left, rect.center().y - 6.5),
            egui::Vec2::splat(13.0),
        );
        icons::paint(ui, Icon::ChevronDown, icon_rect, color);
        ui.painter().galley(
            egui::pos2(left + 17.0, rect.center().y - galley.size().y * 0.5),
            galley,
            color,
        );
        if response.clicked() && interactive {
            self.nav_expanded = false;
        }
        ui.add_space(2.0);

        // Three rows of three: nine labelled tabs never overflow the panel,
        // even at the largest UI scale.
        let spacing = ui.spacing().item_spacing.x;
        let cols = 3.0;
        let width = ((ui.available_width() - spacing * (cols - 1.0)) / cols).max(1.0);
        for row in entries.chunks(3) {
            ui.horizontal(|ui| {
                for (tab, icon_kind, label) in row {
                    let response = icons::nav_button(
                        ui,
                        width,
                        theme::TOUCH_MIN,
                        *icon_kind,
                        label,
                        self.tab == *tab,
                        accent,
                        idle,
                    );
                    if response.clicked() && interactive {
                        self.tab = *tab;
                    }
                }
            });
        }
    }

    fn add_account_section(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let accent = accent(ui);
        section(
            ui,
            "add_account",
            Icon::Plus,
            strings.pick("Add account", "Hesap ekle", "Добавить аккаунт"),
            true,
            |ui| {
                ui.label(
                    RichText::new(strings.pick(
                        "Log in from the app with a QR code or your Steam username and password.",
                        "QR kod veya Steam kullanıcı adı/şifresiyle uygulama içinden giriş yapın.",
                        "Войдите в приложение по QR-коду или логину и паролю Steam.",
                    ))
                    .size(10.5)
                    .color(muted(ui)),
                );
                ui.horizontal_wrapped(|ui| {
                    if icons::button(
                        ui,
                        Icon::Qr,
                        strings.pick("QR login", "QR ile giriş", "Вход по QR"),
                        accent,
                    ) {
                        let mut manager = QrAuthManager::new();
                        manager.start();
                        self.qr = Some(manager);
                        self.qr_handled = false;
                        self.add_open = false;
                    }
                    if icons::button(
                        ui,
                        Icon::Key,
                        strings.pick(
                            "Username & password",
                            "Kullanıcı adı & şifre",
                            "Логин и пароль",
                        ),
                        accent,
                    ) {
                        if let Some(manager) = &mut self.qr {
                            manager.stop();
                        }
                        self.qr = None;
                        self.add_open = true;
                    }
                });

                let qr_status = self
                    .qr
                    .as_ref()
                    .and_then(|manager| manager.status.lock().map(|status| status.clone()).ok());
                if let Some(status) = qr_status {
                    ui.add_space(6.0);
                    match status {
                        QrAuthStatus::Idle => {}
                        QrAuthStatus::Loading => {
                            ui.horizontal_wrapped(|ui| {
                                ui.spinner();
                                ui.label(
                                    RichText::new(strings.pick(
                                        "Preparing the QR code...",
                                        "QR kod hazırlanıyor...",
                                        "Подготовка QR-кода...",
                                    ))
                                    .size(11.0),
                                );
                            });
                        }
                        QrAuthStatus::WaitingForScan { modules, width, .. } => {
                            ui.label(
                                RichText::new(strings.pick(
                                    "Scan with Steam Mobile: Steam Guard > Scan QR code.",
                                    "Steam Mobile ile tarayın: Steam Guard > QR kod tara.",
                                    "Сканируйте в Steam Mobile: Steam Guard > Сканировать QR.",
                                ))
                                .size(10.5)
                                .color(muted(ui)),
                            );
                            draw_qr(ui, &modules, width);
                            if ui
                                .button(strings.pick("Cancel", "İptal", "Отмена"))
                                .clicked()
                            {
                                if let Some(manager) = &mut self.qr {
                                    manager.stop();
                                }
                                self.qr = None;
                            }
                        }
                        QrAuthStatus::Success {
                            account_name,
                            refresh_token,
                        } => {
                            if !self.qr_handled {
                                self.qr_handled = true;
                                match crate::add_account_with_token(&account_name, &refresh_token) {
                                    Ok(_) => {
                                        push_log(
                                            &self.log,
                                            format!(
                                                "{}{account_name}",
                                                strings.pick(
                                                    "Account added via QR: ",
                                                    "QR ile hesap eklendi: ",
                                                    "Аккаунт добавлен по QR: "
                                                )
                                            ),
                                        );
                                        if let Some(manager) = &mut self.qr {
                                            manager.stop();
                                        }
                                        self.qr = None;
                                    }
                                    Err(error) => {
                                        push_log(
                                            &self.log,
                                            format!(
                                                "{}{error}",
                                                strings.pick(
                                                    "Add error: ",
                                                    "Ekleme hatası: ",
                                                    "Ошибка добавления: "
                                                )
                                            ),
                                        );
                                        self.qr = None;
                                    }
                                }
                            }
                        }
                        QrAuthStatus::Error(error) => {
                            ui.label(RichText::new(error).size(11.0).color(theme::danger(ui)));
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .button(strings.pick("Retry", "Tekrar dene", "Повторить"))
                                    .clicked()
                                {
                                    let mut manager = QrAuthManager::new();
                                    manager.start();
                                    self.qr = Some(manager);
                                    self.qr_handled = false;
                                }
                                if ui
                                    .button(strings.pick("Cancel", "İptal", "Отмена"))
                                    .clicked()
                                {
                                    if let Some(manager) = &mut self.qr {
                                        manager.stop();
                                    }
                                    self.qr = None;
                                }
                            });
                        }
                    }
                }

                if self.add_open && self.qr.is_none() {
                    ui.add_space(6.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.add_username)
                            .hint_text(strings.pick(
                                "Steam username",
                                "Steam kullanıcı adı",
                                "Логин Steam",
                            ))
                            .desired_width(f32::INFINITY),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.add_password)
                            .password(true)
                            .hint_text(strings.pick("Password", "Şifre", "Пароль"))
                            .desired_width(f32::INFINITY),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.add_secret)
                            .hint_text(strings.pick(
                                "Shared secret (optional, for 2FA)",
                                "Shared secret (isteğe bağlı, 2FA)",
                                "Shared secret (необязательно, 2FA)",
                            ))
                            .desired_width(f32::INFINITY),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.add_title)
                            .hint_text(strings.pick(
                                "Custom title (optional)",
                                "Özel başlık (isteğe bağlı)",
                                "Свой заголовок (необязательно)",
                            ))
                            .desired_width(f32::INFINITY),
                    );
                    ui.horizontal_wrapped(|ui| {
                        if icons::button(
                            ui,
                            Icon::Check,
                            strings.pick("Add and start", "Ekle ve başlat", "Добавить"),
                            theme::success(ui),
                        ) {
                            let secret = if self.add_secret.trim().is_empty() {
                                None
                            } else {
                                Some(self.add_secret.clone())
                            };
                            let title = if self.add_title.trim().is_empty() {
                                None
                            } else {
                                Some(self.add_title.clone())
                            };
                            match crate::add_account(
                                &self.add_username,
                                &self.add_password,
                                secret,
                                title,
                            ) {
                                Ok(_) => {
                                    push_log(
                                        &self.log,
                                        format!(
                                            "{}{}",
                                            strings.pick(
                                                "Account added: ",
                                                "Hesap eklendi: ",
                                                "Аккаунт добавлен: "
                                            ),
                                            self.add_username.trim()
                                        ),
                                    );
                                    self.add_username.clear();
                                    self.add_password.clear();
                                    self.add_secret.clear();
                                    self.add_title.clear();
                                    self.add_open = false;
                                }
                                Err(error) => push_log(
                                    &self.log,
                                    format!(
                                        "{}{error}",
                                        strings.pick(
                                            "Add error: ",
                                            "Ekleme hatası: ",
                                            "Ошибка добавления: "
                                        )
                                    ),
                                ),
                            }
                        }
                        if ui
                            .button(strings.pick("Cancel", "İptal", "Отмена"))
                            .clicked()
                        {
                            self.add_open = false;
                        }
                    });
                }
            },
        );
    }

    fn game_search_section(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let accounts = crate::account_views();
        let accent = accent(ui);
        let mut add_request: Option<(u64, u32, String)> = None;
        let mut open_add = false;

        section(
            ui,
            "game_search",
            Icon::Store,
            strings.pick("Search Steam games", "Steam'de oyun ara", "Поиск игр Steam"),
            false,
            |ui| {
                ui.label(
                    RichText::new(strings.pick(
                        "Search the Steam Store and add a game to any account.",
                        "Steam Mağazasında arayın ve bir oyunu istediğiniz hesaba ekleyin.",
                        "Ищите в Steam Store и добавляйте игры в любой аккаунт.",
                    ))
                    .size(10.5)
                    .color(muted(ui)),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.store_search)
                            .hint_text(strings.pick(
                                "Game name (e.g. Rust, Portal)...",
                                "Oyun adı (örn. Rust, Portal)...",
                                "Название игры (напр. Rust, Portal)...",
                            ))
                            .desired_width(f32::INFINITY),
                    );
                    let searching = self.store_searching.load(Ordering::Relaxed);
                    let label = if searching {
                        strings.pick("Searching...", "Aranıyor...", "Поиск...")
                    } else {
                        strings.pick("Search", "Ara", "Найти")
                    };
                    if ui
                        .add_enabled(
                            !searching && !self.store_search.trim().is_empty(),
                            egui::Button::new(label).small(),
                        )
                        .clicked()
                    {
                        start_store_search(
                            self.store_search.trim().to_string(),
                            Arc::clone(&self.store_results),
                            Arc::clone(&self.store_searching),
                            ui.ctx().clone(),
                        );
                    }
                    if searching {
                        ui.spinner();
                    }
                });

                if accounts.is_empty() {
                    ui.label(
                        RichText::new(strings.pick(
                            "Add an account first.",
                            "Önce bir hesap ekleyin.",
                            "Сначала добавьте аккаунт.",
                        ))
                        .size(11.0)
                        .color(muted(ui)),
                    );
                } else {
                    if self.store_target.is_none()
                        || !accounts.iter().any(|a| Some(a.id) == self.store_target)
                    {
                        self.store_target = Some(accounts[0].id);
                    }
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(strings.pick(
                            "Add to account:",
                            "Hesaba ekle:",
                            "Добавить в аккаунт:",
                        ))
                        .size(10.5)
                        .color(muted(ui)),
                    );
                    ui.horizontal_wrapped(|ui| {
                        for account in &accounts {
                            let selected = self.store_target == Some(account.id);
                            if ui.selectable_label(selected, &account.username).clicked() {
                                self.store_target = Some(account.id);
                            }
                        }
                    });

                    let results = self
                        .store_results
                        .lock()
                        .map(|results| results.clone())
                        .unwrap_or_default();
                    if !results.is_empty() {
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical()
                            .id_salt("panel_store_results")
                            .max_height(220.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                for (app_id, name) in results.iter().take(15) {
                                    ui.horizontal_wrapped(|ui| {
                                        if ui
                                            .small_button(strings.pick("Add", "Ekle", "Добавить"))
                                            .clicked()
                                        {
                                            if let Some(target) = self.store_target {
                                                add_request = Some((target, *app_id, name.clone()));
                                            }
                                        }
                                        ui.label(RichText::new(name).size(11.0));
                                        ui.label(
                                            RichText::new(format!("#{app_id}"))
                                                .size(9.5)
                                                .color(muted(ui)),
                                        );
                                    });
                                }
                            });
                    } else if !self.store_search.trim().is_empty()
                        && !self.store_searching.load(Ordering::Relaxed)
                    {
                        ui.label(
                            RichText::new(strings.pick(
                                "No results yet. Tap Search.",
                                "Henüz sonuç yok. Ara'ya dokunun.",
                                "Пока нет результатов. Нажмите «Найти».",
                            ))
                            .size(10.5)
                            .color(muted(ui)),
                        );
                    }
                }

                ui.add_space(4.0);
                if icons::button(
                    ui,
                    Icon::Plus,
                    strings.pick("Add by AppID", "AppID ile ekle", "Добавить по AppID"),
                    accent,
                ) {
                    open_add = true;
                }
                if open_add {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.manual_appid)
                                .hint_text("AppID")
                                .desired_width(80.0),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.manual_name)
                                .hint_text(strings.pick("Game name", "Oyun adı", "Название игры"))
                                .desired_width(140.0),
                        );
                        if ui
                            .small_button(strings.pick("Add", "Ekle", "Добавить"))
                            .clicked()
                        {
                            if let (Ok(app_id), Some(target)) =
                                (self.manual_appid.trim().parse::<u32>(), self.store_target)
                            {
                                let name = if self.manual_name.trim().is_empty() {
                                    format!("AppID {app_id}")
                                } else {
                                    self.manual_name.trim().to_string()
                                };
                                add_request = Some((target, app_id, name));
                                self.manual_appid.clear();
                                self.manual_name.clear();
                            }
                        }
                    });
                }
            },
        );

        if let Some((target, app_id, name)) = add_request {
            match crate::add_game_to_account(target, app_id, &name) {
                Ok(()) => push_log(
                    &self.log,
                    strings.pick(
                        "Game added to the account.",
                        "Oyun hesaba eklendi.",
                        "Игра добавлена в аккаунт.",
                    ),
                ),
                Err(error) => push_log(&self.log, error),
            }
        }
    }

    fn dashboard_tab(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        if let Some(id) = self.selected_account {
            self.account_detail_tab(ui, strings, id);
            return;
        }

        let status = crate::service_status();
        let accounts = crate::account_views();
        let accent = accent(ui);
        let color = status_color(ui, &status);
        let mut action: Option<Action> = None;

        let active_count = accounts
            .iter()
            .filter(|account| account.status.to_lowercase().contains("boost"))
            .count();
        egui::Frame::none()
            .fill(Color32::from_rgba_unmultiplied(
                accent.r(),
                accent.g(),
                accent.b(),
                26,
            ))
            .stroke(Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 70),
            ))
            .rounding(theme::RADIUS_CARD)
            .inner_margin(egui::Margin::same(theme::SPACE_M))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(strings.pick(
                        "Service status",
                        "Servis durumu",
                        "Статус сервиса",
                    ))
                    .size(11.0)
                    .color(muted(ui)),
                );
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(localize_status(strings, &status))
                            .size(22.0)
                            .strong()
                            .color(color),
                    );
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.label(
                                RichText::new(format!("{active_count}/{}", accounts.len()))
                                    .size(theme::FONT_CAPTION)
                                    .color(color),
                            );
                        },
                    );
                });
                // A thin bar makes the boost ratio readable at a glance.
                let track = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 40);
                let ratio = if accounts.is_empty() {
                    0.0
                } else {
                    active_count as f32 / accounts.len() as f32
                };
                let (bar, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 5.0),
                    egui::Sense::hover(),
                );
                ui.painter()
                    .rect_filled(bar, egui::Rounding::same(3.0), track);
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(
                        bar.min,
                        egui::vec2(bar.width() * ratio, bar.height()),
                    ),
                    egui::Rounding::same(3.0),
                    color,
                );
                ui.add_space(theme::SPACE_XS);
                let message = crate::config_message();
                if !message.is_empty() {
                    ui.label(RichText::new(message).size(11.0).color(accent));
                }
            });

        let total_hours: f64 = accounts.iter().map(|account| account.hours_boosted).sum();
        let total_items: usize = accounts
            .iter()
            .filter_map(|account| account.total_items)
            .sum();
        let total_cards: usize = accounts
            .iter()
            .filter_map(|account| account.card_count)
            .sum();
        let total_value: f64 = accounts
            .iter()
            .flat_map(|account| crate::inventory_items(account.steam_id))
            .filter_map(|item| {
                item.market_price
                    .map(|price| price * f64::from(item.amount.max(1)))
            })
            .sum();

        ui.add_space(8.0);
        let accounts_text = format!("{} {}", accounts.len(), strings.accounts_title);
        let hours_text = format_hours(total_hours, strings);
        let items_text = format!("{total_items} {}", strings.pick("items", "eşya", "предм."));
        let cards_text = format!("{total_cards} {}", strings.pick("cards", "kart", "карт"));
        ui.horizontal_wrapped(|ui| {
            ui.add(Chip {
                icon: Icon::Users,
                text: &accounts_text,
                color: accent,
            });
            ui.add(Chip {
                icon: Icon::Clock,
                text: &hours_text,
                color: theme::success(ui),
            });
            ui.add(Chip {
                icon: Icon::Box,
                text: &items_text,
                color: theme::warning(ui),
            });
            ui.add(Chip {
                icon: Icon::Card,
                text: &cards_text,
                color: theme::danger(ui),
            });
            if total_value > 0.0 {
                let value_text = format!("≈ ${total_value:.2}");
                ui.add(Chip {
                    icon: Icon::Coin,
                    text: &value_text,
                    color: theme::success(ui),
                });
            }
        });

        let warnings: Vec<(String, String)> = accounts
            .iter()
            .filter_map(|account| {
                let lower = account.status.to_lowercase();
                if lower.contains("hata")
                    || lower.contains("error")
                    || lower.contains("guard")
                    || lower.contains("yeniden")
                    || lower.contains("reconnect")
                    || lower.contains("bağlan")
                {
                    Some((
                        account.username.clone(),
                        localize_status(strings, &account.status),
                    ))
                } else {
                    None
                }
            })
            .collect();
        if !warnings.is_empty() {
            ui.add_space(6.0);
            egui::Frame::none()
                .fill(Color32::from_rgba_unmultiplied(240, 190, 90, 26))
                .stroke(Stroke::new(1.0_f32, theme::warning(ui)))
                .rounding(10.0)
                .inner_margin(egui::Margin::symmetric(10.0, 7.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for (username, status) in &warnings {
                        ui.horizontal_wrapped(|ui| {
                            icons::icon(ui, Icon::Ban, 12.0, theme::warning(ui));
                            ui.label(RichText::new(username).size(11.0).strong());
                            ui.label(RichText::new(status).size(10.5).color(muted(ui)));
                        });
                    }
                });
        }

        if let Some(optimized) = self.controller.as_ref().and_then(|c| c.battery_optimized()) {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let color = if optimized {
                    theme::warning(ui)
                } else {
                    theme::success(ui)
                };
                icons::icon(ui, Icon::Battery, 13.0, color);
                ui.label(
                    RichText::new(if optimized {
                        strings.pick(
                            "Battery optimization is on; background boosting may be limited.",
                            "Pil optimizasyonu açık; arka plan boost'u kısıtlanabilir.",
                            "Оптимизация батареи включена; фон может ограничиваться.",
                        )
                    } else {
                        strings.pick(
                            "Battery optimization exemption is active.",
                            "Pil optimizasyonu muafiyeti aktif.",
                            "Исключение из оптимизации батареи активно.",
                        )
                    })
                    .size(10.5)
                    .color(muted(ui)),
                );
                if optimized
                    && ui
                        .small_button(strings.pick("Fix", "Düzelt", "Исправить"))
                        .clicked()
                {
                    action = Some(Action::Battery);
                }
            });
        }

        ui.add_space(8.0);
        let active_accounts = accounts
            .iter()
            .filter(|account| account.status.to_lowercase().contains("boost"))
            .count();
        let parallel_games: usize = accounts
            .iter()
            .filter(|account| account.status.to_lowercase().contains("boost"))
            .map(|account| {
                crate::active_drops(account.steam_id).len().max(
                    if account.card_count.unwrap_or(0) > 0 {
                        1
                    } else {
                        0
                    },
                )
            })
            .sum();
        let remaining_drops: u32 = accounts
            .iter()
            .flat_map(|account| crate::active_drops(account.steam_id))
            .map(|drop| drop.remaining_cards)
            .sum();
        let inventory_total: usize = accounts
            .iter()
            .filter_map(|account| account.total_items)
            .sum();

        ui.horizontal_wrapped(|ui| {
            let parallel_text = format!(
                "{} {}",
                parallel_games,
                strings.pick("parallel", "paralel", "паралл.")
            );
            ui.add(Chip {
                icon: Icon::Play,
                text: &parallel_text,
                color: theme::success(ui),
            });
            let drops_text = format!(
                "{} {}",
                remaining_drops,
                strings.pick("drops left", "drop kaldı", "дропов")
            );
            ui.add(Chip {
                icon: Icon::Drop,
                text: &drops_text,
                color: theme::warning(ui),
            });
        });


        ui.add_space(8.0);
        section(
            ui,
            "free_games",
            Icon::Gift,
            strings.pick(
                "Free games & discovery",
                "Ücretsiz oyunlar & keşif",
                "Бесплатные игры",
            ),
            false,
            |ui| {
                ui.label(
                    RichText::new(strings.pick(
                        "Scans +1 and temporary 100% off games and claims them on every connected account. The Discovery Queue clears seasonal event cards.",
                        "+1 ve geçici %100 indirimli oyunları tarar, bağlı tüm hesaplarda alır. Keşif Kuyruğu etkinlik kartlarını tamamlar.",
                        "Сканирует бесплатные игры и получает их на всех аккаунтах.",
                    ))
                    .size(10.0)
                    .color(muted(ui)),
                );
                ui.horizontal_wrapped(|ui| {
                    if icons::button(
                        ui,
                        Icon::Gift,
                        strings.pick("Claim free games", "Ücretsiz oyun al", "Получить игры"),
                        theme::success(ui),
                    ) {
                        self.run_action(Action::ClaimFreeGames, ui.ctx());
                    }
                    for account in &accounts {
                        if account.steam_id == 0 {
                            continue;
                        }
                        if ui
                            .small_button(format!(
                                "{}: {}",
                                strings.pick("Discovery", "Keşif", "Discovery"),
                                account.username
                            ))
                            .clicked()
                        {
                            match crate::complete_discovery(account.id) {
                                Ok(()) => push_log(
                                    &self.log,
                                    format!(
                                        "{}{}",
                                        strings.pick(
                                            "Discovery queue started: ",
                                            "Keşif kuyruğu başlatıldı: ",
                                            "Discovery запущен: "
                                        ),
                                        account.username
                                    ),
                                ),
                                Err(error) => push_log(&self.log, error),
                            }
                        }
                    }
                });
            },
        );

        let total_sold: u64 = accounts
            .iter()
            .map(|account| account.total_items_sold)
            .sum();
        let gross: f64 = accounts
            .iter()
            .map(|account| account.total_gross_earned)
            .sum();
        let net: f64 = accounts
            .iter()
            .map(|account| account.total_net_earned)
            .sum();
        let history = crate::trade_history();
        let traded_items: usize = history.iter().map(|entry| entry.item_count).sum();
        let mut game_counts: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for account in &accounts {
            for item in crate::inventory_items(account.steam_id) {
                if !item.game_name.trim().is_empty() {
                    *game_counts.entry(item.game_name).or_insert(0) += 1;
                }
            }
        }
        let most_game = game_counts
            .into_iter()
            .max_by_key(|(_, count)| *count)
            .map(|(name, _)| name)
            .unwrap_or_else(|| "-".to_string());

        section(
            ui,
            "account_stats",
            Icon::Chart,
            strings.pick(
                "Account statistics & earnings",
                "Hesap istatistikleri & kazanç",
                "Статистика и доход",
            ),
            false,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{}: {:.1} {}",
                            strings.pick("Total boost hours", "Toplam boost saati", "Всего часов"),
                            total_hours,
                            strings.hours_unit
                        ))
                        .size(11.0),
                    );
                    ui.label(
                        RichText::new(format!(
                            "{}: {}",
                            strings.pick("Items sold", "Satılan eşya", "Продано"),
                            total_sold
                        ))
                        .size(11.0),
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{}: ${gross:.2}",
                            strings.pick("Gross", "Brüt", "Валовой")
                        ))
                        .size(11.0)
                        .color(theme::warning(ui)),
                    );
                    ui.label(
                        RichText::new(format!(
                            "{}: ${net:.2}",
                            strings.pick("Net", "Net", "Чистый")
                        ))
                        .size(11.0)
                        .color(theme::success(ui)),
                    );
                    ui.label(
                        RichText::new(format!(
                            "{}: {most_game}",
                            strings.pick("Most boosted game", "En çok boostlanan", "Топ игра")
                        ))
                        .size(11.0)
                        .color(muted(ui)),
                    );
                });
                ui.label(
                    RichText::new(format!(
                        "{}: {} · {} {}",
                        strings.pick("Trade history", "Takas geçmişi", "История обменов"),
                        history.len(),
                        traded_items,
                        strings.pick("items", "eşya", "предм.")
                    ))
                    .size(10.0)
                    .color(muted(ui)),
                );
            },
        );

        if !accounts.is_empty() {
            let max_hours = accounts
                .iter()
                .map(|account| account.hours_boosted)
                .fold(0.0_f64, f64::max)
                .max(1.0);
            section(
                ui,
                "boost_graph",
                Icon::Chart,
                strings.pick(
                    "Multi-account boost graph",
                    "Çoklu hesap boost grafiği",
                    "График буста",
                ),
                false,
                |ui| {
                    for account in &accounts {
                        let boosting = account.status.to_lowercase().contains("boost");
                        let fraction = (account.hours_boosted / max_hours).clamp(0.0, 1.0) as f32;
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&account.username).size(10.0).color(muted(ui)));
                            let (rect, _) = ui.allocate_exact_size(
                                Vec2::new((ui.available_width() - 90.0).max(60.0), 10.0),
                                egui::Sense::hover(),
                            );
                            ui.painter().rect_filled(
                                rect,
                                4.0,
                                Color32::from_rgba_unmultiplied(120, 130, 150, 40),
                            );
                            let mut fill = rect;
                            fill.set_width(rect.width() * fraction);
                            ui.painter().rect_filled(
                                fill,
                                4.0,
                                if boosting {
                                    theme::success(ui)
                                } else {
                                    theme::danger(ui)
                                },
                            );
                            ui.label(
                                RichText::new(short_hours(account.hours_boosted))
                                    .size(9.5)
                                    .color(muted(ui)),
                            );
                        });
                    }
                },
            );
        }

        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.dashboard_game_filter)
                .hint_text(strings.pick(
                    "Quick filter: account or game name...",
                    "Hızlı filtre: hesap veya oyun adı...",
                    "Фильтр: аккаунт или игра...",
                ))
                .desired_width(f32::INFINITY),
        );
        let account_filter = self.dashboard_game_filter.trim().to_lowercase();
        let visible_accounts: Vec<&crate::AccountRow> = accounts
            .iter()
            .filter(|account| {
                if account_filter.is_empty() {
                    return true;
                }
                account.username.to_lowercase().contains(&account_filter)
                    || crate::inventory_items(account.steam_id)
                        .iter()
                        .any(|item| item.game_name.to_lowercase().contains(&account_filter))
            })
            .collect();

        ui.add_space(8.0);
        section(
            ui,
            "accounts",
            Icon::Users,
            strings.accounts_title,
            true,
            |ui| {
                if visible_accounts.is_empty() {
                    ui.label(RichText::new(strings.no_accounts).strong());
                    ui.label(
                        RichText::new(strings.no_accounts_hint)
                            .size(11.0)
                            .color(muted(ui)),
                    );
                } else {
                    for account in &visible_accounts {
                        if account_card(ui, account, strings) {
                            self.open_account(account.id);
                        }
                        ui.add_space(6.0);
                    }
                }
            },
        );

        let recent_drops = supbooster_core::inventory::get_recent_card_drops();
        if !recent_drops.is_empty() {
            section(
                ui,
                "recent_drops",
                Icon::Gift,
                strings.pick(
                    "Recent card drops",
                    "Son kart düşmeleri",
                    "Последние выпадения карт",
                ),
                false,
                |ui| {
                    for drop in recent_drops.iter().rev().take(8) {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&drop.card_name).size(11.0).strong());
                            ui.label(RichText::new(&drop.game_name).size(10.5).color(muted(ui)));
                            ui.label(
                                RichText::new(&drop.username)
                                    .size(10.5)
                                    .color(ui.visuals().selection.bg_fill),
                            );
                            if !drop.market_price.is_empty() {
                                ui.label(
                                    RichText::new(&drop.market_price)
                                        .size(10.5)
                                        .color(theme::success(ui)),
                                );
                            }
                            ui.label(RichText::new(&drop.timestamp).size(9.5).color(muted(ui)));
                        });
                    }
                },
            );
        }

        section(
            ui,
            "diagnostics",
            Icon::Wrench,
            strings.pick("Diagnostics", "Tanılama", "Диагностика"),
            false,
            |ui| {
                ui.label(
                    RichText::new(strings.pick(
                        "Soft keyboard test:",
                        "Yumuşak klavye testi:",
                        "Тест клавиатуры:",
                    ))
                    .size(11.0),
                );
                ui.text_edit_singleline(&mut self.probe_text);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Steam CM").clicked() {
                        action = Some(Action::ProbeCm);
                    }
                    if ui.button("HTTPS").clicked() {
                        action = Some(Action::ProbeHttps);
                    }
                    if ui
                        .button(strings.pick("Clear", "Temizle", "Очистить"))
                        .clicked()
                    {
                        action = Some(Action::ClearLog);
                    }
                });
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .max_height(180.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for line in self.log.lock().unwrap().iter() {
                            ui.label(RichText::new(line).size(10.5));
                        }
                    });
            },
        );

        if let Some(action) = action {
            self.run_action(action, ui.ctx());
        }
    }

    fn account_detail_tab(&mut self, ui: &mut egui::Ui, strings: &Strings, id: u64) {
        let detail = match crate::account_detail(id) {
            Some(detail) => detail,
            None => {
                self.selected_account = None;
                self.detail_draft = None;
                return;
            }
        };

        if self.detail_draft.as_ref().map(|draft| draft.id) != Some(id) {
            self.detail_draft = Some(AccountDraft {
                id,
                custom_title: detail.custom_title.clone(),
                persona_state: detail.persona_state,
                games: detail.games.clone(),
                proxy: detail.proxy.clone(),
                backup_proxy: detail.backup_proxy.clone(),
                preset_enabled: detail.preset_enabled,
                preset_start: detail.preset_start_hour,
                preset_end: detail.preset_end_hour,
                shared_secret: detail.shared_secret.clone(),
                identity_secret: detail.identity_secret.clone(),
                afk_reply: detail.afk_reply_custom.clone(),
                dirty: false,
            });
        }

        let mut draft = match self.detail_draft.take() {
            Some(draft) => draft,
            None => return,
        };
        let mut go_back = false;
        let mut save_requested = false;
        let mut refresh_library = false;
        let accent = accent(ui);

        ui.horizontal_wrapped(|ui| {
            if ui
                .button(RichText::new(strings.pick("< Back", "< Geri", "< Назад")).size(13.0))
                .clicked()
            {
                go_back = true;
            }
            ui.label(RichText::new(&detail.username).size(19.0).strong());
            pill(
                ui,
                &localize_status(strings, &detail.status),
                status_color(ui, &detail.status),
            );
        });
        ui.add_space(4.0);

        ui.horizontal_wrapped(|ui| {
            if icons::button(
                ui,
                Icon::Play,
                strings.pick("Start", "Başlat", "Старт"),
                theme::success(ui),
            ) {
                match crate::start_account(id) {
                    Ok(()) => push_log(
                        &self.log,
                        strings.pick("Account started.", "Hesap başlatıldı.", "Аккаунт запущен."),
                    ),
                    Err(error) => push_log(&self.log, error),
                }
            }
            if icons::button(
                ui,
                Icon::Stop,
                strings.pick("Stop", "Durdur", "Стоп"),
                theme::danger(ui),
            ) {
                match crate::stop_account(id) {
                    Ok(()) => push_log(
                        &self.log,
                        strings.pick(
                            "Account stopped.",
                            "Hesap durduruldu.",
                            "Аккаунт остановлен.",
                        ),
                    ),
                    Err(error) => push_log(&self.log, error),
                }
            }
            if icons::button(
                ui,
                Icon::Restart,
                strings.pick("Restart", "Yeniden başlat", "Перезапуск"),
                accent,
            ) {
                match crate::restart_account(id) {
                    Ok(()) => push_log(
                        &self.log,
                        strings.pick(
                            "Account restarting...",
                            "Hesap yeniden başlatılıyor...",
                            "Аккаунт перезапускается...",
                        ),
                    ),
                    Err(error) => push_log(&self.log, error),
                }
            }
        });

        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            let healthy = !detail.vac_banned && !detail.trade_banned && !detail.limited_account;
            if detail.vac_banned {
                pill(ui, "VAC ban", theme::danger(ui));
            }
            if detail.trade_banned {
                pill(ui, "Trade ban", theme::danger(ui));
            }
            if detail.limited_account {
                pill(
                    ui,
                    strings.pick("Limited", "Sınırlı", "Ограничен"),
                    theme::warning(ui),
                );
            }
            if healthy {
                pill(
                    ui,
                    strings.pick("Healthy", "Sağlıklı", "Здоров"),
                    theme::success(ui),
                );
            }
            if let Some(checked) = &detail.health_last_checked {
                ui.label(RichText::new(checked).size(9.5).color(muted(ui)));
            }
            if ui
                .small_button(strings.pick("Check health", "Sağlığı denetle", "Проверить"))
                .clicked()
            {
                match crate::refresh_account_health(id) {
                    Ok(()) => push_log(
                        &self.log,
                        strings.pick(
                            "Health check started.",
                            "Sağlık denetimi başlatıldı.",
                            "Проверка запущена.",
                        ),
                    ),
                    Err(error) => push_log(&self.log, error),
                }
            }
        });

        if detail.status.to_lowercase().contains("guard") {
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.guard_code)
                        .hint_text(strings.pick(
                            "Steam Guard code",
                            "Steam Guard kodu",
                            "Код Steam Guard",
                        ))
                        .desired_width(140.0),
                );
                if ui
                    .button(strings.pick("Submit code", "Kodu gönder", "Отправить код"))
                    .clicked()
                {
                    match crate::submit_guard(id, &self.guard_code) {
                        Ok(()) => {
                            push_log(
                                &self.log,
                                strings.pick(
                                    "Steam Guard code sent.",
                                    "Steam Guard kodu gönderildi.",
                                    "Код Steam Guard отправлен.",
                                ),
                            );
                            self.guard_code.clear();
                        }
                        Err(error) => push_log(&self.log, error),
                    }
                }
            });
        }
        ui.add_space(4.0);

        section(
            ui,
            "detail_summary",
            Icon::User,
            &detail.username,
            true,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    icons::label_inline(
                        ui,
                        Icon::Clock,
                        &format_hours(detail.hours_boosted, strings),
                        11.0,
                        ui.visuals().text_color(),
                    );
                    ui.label(
                        RichText::new(format!("SteamID {}", detail.steam_id))
                            .size(10.5)
                            .color(muted(ui)),
                    );
                });
            },
        );

        section(
            ui,
            "detail_presence",
            Icon::Palette,
            strings.label_custom_title,
            true,
            |ui| {
                ui.label(
                    RichText::new(strings.label_custom_title_hint)
                        .size(10.5)
                        .color(muted(ui)),
                );
                let response = ui.add(
                    egui::TextEdit::multiline(&mut draft.custom_title)
                        .hint_text(strings.label_custom_title_hint)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
                if response.changed() {
                    draft.dirty = true;
                }

                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(strings.pick("Tags:", "Etiketler:", "Теги:"))
                            .size(10.5)
                            .color(muted(ui)),
                    );
                    for tag in ["(hours)h", "(games) games", "{time}", "{date}"] {
                        if ui.small_button(tag).clicked() {
                            append_tag(&mut draft.custom_title, tag);
                            draft.dirty = true;
                        }
                    }
                });

                let preview = supbooster_core::steam::preview_dynamic_title(
                    draft.custom_title.trim(),
                    detail.hours_boosted,
                    draft.games.len(),
                );
                if !preview.is_empty() {
                    ui.label(
                        RichText::new(format!(
                            "{}: {preview}",
                            strings.pick("Preview", "Önizleme", "Предпросмотр")
                        ))
                        .size(11.0)
                        .color(accent),
                    );
                }

                ui.add_space(4.0);
                ui.label(RichText::new(strings.label_persona_status).size(11.0));
                egui::ComboBox::from_id_salt("detail_persona_combo")
                    .selected_text(persona_label(strings, draft.persona_state))
                    .show_ui(ui, |ui| {
                        for persona in [
                            PersonaState::Online,
                            PersonaState::Invisible,
                            PersonaState::Away,
                            PersonaState::Busy,
                        ] {
                            if ui
                                .selectable_value(
                                    &mut draft.persona_state,
                                    persona,
                                    persona_label(strings, persona),
                                )
                                .changed()
                            {
                                draft.dirty = true;
                            }
                        }
                    });
            },
        );

        section(
            ui,
            "detail_credentials",
            Icon::Shield,
            strings.pick(
                "Steam Guard & secrets",
                "Steam Guard & gizli anahtarlar",
                "Steam Guard и секреты",
            ),
            false,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    if detail.refresh_token_present {
                        pill(
                            ui,
                            strings.pick("QR session", "QR oturumu", "QR сессия"),
                            theme::success(ui),
                        );
                    } else {
                        pill(
                            ui,
                            strings.pick("No QR session", "QR oturumu yok", "Нет QR сессии"),
                            muted(ui),
                        );
                    }
                    if detail.identity_secret_present {
                        pill(
                            ui,
                            strings.pick(
                                "Market confirm ready",
                                "Pazar onayı hazır",
                                "Подтверждение готово",
                            ),
                            accent,
                        );
                    }
                });
                ui.label(
                    RichText::new(strings.pick(
                        "Shared secret (auto 2FA)",
                        "Shared secret (otomatik 2FA)",
                        "Shared secret (2FA)",
                    ))
                    .size(10.5)
                    .color(muted(ui)),
                );
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut draft.shared_secret)
                            .password(true)
                            .hint_text("shared_secret")
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    draft.dirty = true;
                }
                ui.label(
                    RichText::new(strings.pick(
                        "Identity secret (market confirmation)",
                        "Identity secret (pazar onayı)",
                        "Identity secret (подтверждение)",
                    ))
                    .size(10.5)
                    .color(muted(ui)),
                );
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut draft.identity_secret)
                            .password(true)
                            .hint_text("identity_secret")
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    draft.dirty = true;
                }
                ui.label(
                    RichText::new(strings.pick(
                        "Custom AFK reply",
                        "Özel AFK yanıtı",
                        "Свой AFK-ответ",
                    ))
                    .size(10.5)
                    .color(muted(ui)),
                );
                if ui
                    .add(
                        egui::TextEdit::multiline(&mut draft.afk_reply)
                            .hint_text(strings.pick(
                                "I am AFK, I will reply later.",
                                "Şu an AFK'yım, sonra yanıtlarım.",
                                "Я AFK, отвечу позже.",
                            ))
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    draft.dirty = true;
                }
            },
        );

        section(
            ui,
            "detail_games",
            Icon::Play,
            strings.label_games_to_boost,
            true,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} {}",
                            draft.games.len(),
                            strings.games_count_unit
                        ))
                        .size(11.0)
                        .strong(),
                    );
                    let can_add_all = !detail.owned_games.is_empty();
                    if ui
                        .add_enabled(
                            can_add_all,
                            egui::Button::new(strings.pick(
                                "Add all games",
                                "Tüm oyunları ekle",
                                "Добавить все игры",
                            ))
                            .small(),
                        )
                        .clicked()
                    {
                        let mut changed = false;
                        for game in &detail.owned_games {
                            if !draft.games.iter().any(|g| g.app_id == game.app_id) {
                                draft.games.push(game.clone());
                                changed = true;
                            }
                        }
                        if changed {
                            draft.dirty = true;
                        }
                    }
                    if ui
                        .add_enabled(
                            !draft.games.is_empty(),
                            egui::Button::new(strings.pick(
                                "Clear all",
                                "Tümünü temizle",
                                "Очистить",
                            ))
                            .small(),
                        )
                        .clicked()
                    {
                        draft.games.clear();
                        draft.dirty = true;
                    }
                    if draft.dirty {
                        ui.label(
                            RichText::new(strings.pick(
                                "Unsaved changes",
                                "Kaydedilmemiş değişiklikler",
                                "Несохранённые изменения",
                            ))
                            .size(10.0)
                            .color(theme::warning(ui)),
                        );
                    }
                });

                if draft.games.is_empty() {
                    ui.label(
                        RichText::new(strings.pick(
                            "No games selected yet.",
                            "Henüz oyun seçilmedi.",
                            "Игры не выбраны.",
                        ))
                        .size(11.0)
                        .color(muted(ui)),
                    );
                } else {
                    let selected_games = draft.games.clone();
                    egui::ScrollArea::vertical()
                        .id_salt("detail_selected_games")
                        .max_height(170.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for game in selected_games {
                                ui.horizontal_wrapped(|ui| {
                                    if ui.small_button("x").clicked() {
                                        draft.games.retain(|g| g.app_id != game.app_id);
                                        draft.dirty = true;
                                    }
                                    ui.label(RichText::new(&game.name).size(11.0));
                                    ui.label(
                                        RichText::new(format!("#{}", game.app_id))
                                            .size(10.0)
                                            .color(muted(ui)),
                                    );
                                });
                            }
                        });
                }

                ui.add_space(6.0);
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    icons::icon(ui, Icon::Search, 12.0, muted(ui));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.detail_search)
                            .hint_text(strings.pick(
                                "Search your Steam library...",
                                "Steam kütüphanende ara...",
                                "Поиск в библиотеке Steam...",
                            ))
                            .desired_width(f32::INFINITY),
                    );
                    let refreshing = crate::busy_state().games;
                    let label = if refreshing {
                        strings.pick("Loading...", "Yükleniyor...", "Загрузка...")
                    } else {
                        strings.pick(
                            "Reload library",
                            "Kütüphaneyi yenile",
                            "Обновить библиотеку",
                        )
                    };
                    if ui
                        .add_enabled(!refreshing, egui::Button::new(label).small())
                        .clicked()
                    {
                        refresh_library = true;
                    }
                    if refreshing {
                        ui.spinner();
                    }
                });

                if detail.owned_games.is_empty() && draft.games.is_empty() {
                    ui.label(
                        RichText::new(strings.pick(
                            "Library not loaded yet. Start boosting once or reload the library.",
                            "Kütüphane henüz yüklenmedi. Bir kez boost başlat veya kütüphaneyi yenile.",
                            "Библиотека ещё не загружена. Запустите буст или обновите её.",
                        ))
                        .size(11.0)
                        .color(muted(ui)),
                    );
                } else {
                    let query = self.detail_search.trim().to_lowercase();
                    let matches = |game: &GameEntry| {
                        query.is_empty()
                            || game.name.to_lowercase().contains(&query)
                            || game.app_id.to_string().contains(&query)
                    };
                    let mut filtered: Vec<GameEntry> = detail
                        .owned_games
                        .iter()
                        .filter(|game| matches(game))
                        .cloned()
                        .collect();
                    // Selected games that Steam did not report in the library
                    // stay searchable, so they can be found and removed too.
                    for game in &draft.games {
                        if !detail
                            .owned_games
                            .iter()
                            .any(|owned| owned.app_id == game.app_id)
                            && matches(game)
                        {
                            filtered.push(game.clone());
                        }
                    }
                    filtered.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} / {}",
                                filtered.len().min(150),
                                filtered.len()
                            ))
                            .size(10.0)
                            .color(muted(ui)),
                        );
                        if !query.is_empty()
                            && ui
                                .small_button(strings.pick(
                                    "Add all results",
                                    "Tüm sonuçları ekle",
                                    "Добавить все",
                                ))
                                .clicked()
                        {
                            for game in &filtered {
                                if !draft.games.iter().any(|g| g.app_id == game.app_id) {
                                    draft.games.push((*game).clone());
                                }
                            }
                            draft.dirty = true;
                        }
                    });

                    egui::ScrollArea::vertical()
                        .id_salt("detail_owned_games")
                        .max_height(260.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for game in filtered.iter().take(150) {
                                let in_boost = draft.games.iter().any(|g| g.app_id == game.app_id);
                                ui.horizontal_wrapped(|ui| {
                                    let label = if in_boost {
                                        strings.pick("Remove", "Kaldır", "Убрать")
                                    } else {
                                        strings.pick("Add", "Ekle", "Добавить")
                                    };
                                    if ui.small_button(label).clicked() {
                                        if in_boost {
                                            draft.games.retain(|g| g.app_id != game.app_id);
                                        } else {
                                            draft.games.push((*game).clone());
                                        }
                                        draft.dirty = true;
                                    }
                                    ui.label(RichText::new(&game.name).size(11.0));
                                    ui.label(
                                        RichText::new(format!("#{}", game.app_id))
                                            .size(9.5)
                                            .color(muted(ui)),
                                    );
                                });
                            }
                        });
                }

                ui.add_space(6.0);
                ui.separator();
                ui.label(
                    RichText::new(strings.pick(
                        "Search the Steam Store",
                        "Steam Mağazasında ara",
                        "Поиск в Steam Store",
                    ))
                    .size(11.0)
                    .strong(),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.store_search)
                            .hint_text(strings.pick(
                                "Game name (e.g. Rust, Witcher)...",
                                "Oyun adı (örn. Rust, Witcher)...",
                                "Название игры (напр. Rust, Witcher)...",
                            ))
                            .desired_width(f32::INFINITY),
                    );
                    let searching = self.store_searching.load(Ordering::Relaxed);
                    let label = if searching {
                        strings.pick("Searching...", "Aranıyor...", "Поиск...")
                    } else {
                        strings.pick("Search", "Ara", "Найти")
                    };
                    if ui
                        .add_enabled(
                            !searching && !self.store_search.trim().is_empty(),
                            egui::Button::new(label).small(),
                        )
                        .clicked()
                    {
                        start_store_search(
                            self.store_search.trim().to_string(),
                            Arc::clone(&self.store_results),
                            Arc::clone(&self.store_searching),
                            ui.ctx().clone(),
                        );
                    }
                    if searching {
                        ui.spinner();
                    }
                });

                let store_results = self
                    .store_results
                    .lock()
                    .map(|results| results.clone())
                    .unwrap_or_default();
                if !store_results.is_empty() {
                    egui::ScrollArea::vertical()
                        .id_salt("detail_store_results")
                        .max_height(150.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for (app_id, name) in store_results.iter().take(12) {
                                let added = draft.games.iter().any(|game| game.app_id == *app_id);
                                ui.horizontal_wrapped(|ui| {
                                    if added {
                                        ui.label(
                                            RichText::new(strings.pick(
                                                "Added",
                                                "Eklendi",
                                                "Добавлено",
                                            ))
                                            .size(10.0)
                                            .color(theme::success(ui)),
                                        );
                                    } else if ui
                                        .small_button(strings.pick("Add", "Ekle", "Добавить"))
                                        .clicked()
                                    {
                                        draft.games.push(GameEntry::new(*app_id, name.clone()));
                                        draft.dirty = true;
                                    }
                                    ui.label(RichText::new(name).size(11.0));
                                    ui.label(
                                        RichText::new(format!("#{app_id}"))
                                            .size(9.5)
                                            .color(muted(ui)),
                                    );
                                });
                            }
                        });
                }

                ui.add_space(4.0);
                ui.label(
                    RichText::new(strings.pick(
                        "Add via AppID",
                        "AppID ile ekle",
                        "Добавить по AppID",
                    ))
                    .size(10.5)
                    .color(muted(ui)),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.manual_appid)
                            .hint_text("AppID")
                            .desired_width(80.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.manual_name)
                            .hint_text(strings.pick("Game name", "Oyun adı", "Название игры"))
                            .desired_width(140.0),
                    );
                    if ui
                        .small_button(strings.pick("Add", "Ekle", "Добавить"))
                        .clicked()
                    {
                        if let Ok(app_id) = self.manual_appid.trim().parse::<u32>() {
                            if !draft.games.iter().any(|game| game.app_id == app_id) {
                                let name = if self.manual_name.trim().is_empty() {
                                    format!("AppID {app_id}")
                                } else {
                                    self.manual_name.trim().to_string()
                                };
                                draft.games.push(GameEntry::new(app_id, name));
                                draft.dirty = true;
                            }
                            self.manual_appid.clear();
                            self.manual_name.clear();
                        }
                    }
                });
            },
        );

        section(
            ui,
            "detail_connection",
            Icon::Link,
            strings.pick(
                "Connection & schedule",
                "Bağlantı & zamanlama",
                "Подключение и расписание",
            ),
            false,
            |ui| {
                ui.label(
                    RichText::new(strings.pick(
                        "Proxy (optional)",
                        "Proxy (isteğe bağlı)",
                        "Прокси (необязательно)",
                    ))
                    .size(10.5)
                    .color(muted(ui)),
                );
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut draft.proxy)
                            .hint_text("socks5://user:pass@host:port")
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    draft.dirty = true;
                }
                ui.label(
                    RichText::new(strings.pick(
                        "Backup proxy (optional)",
                        "Yedek proxy (isteğe bağlı)",
                        "Резервный прокси (необязательно)",
                    ))
                    .size(10.5)
                    .color(muted(ui)),
                );
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut draft.backup_proxy)
                            .hint_text("http://host:port")
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    draft.dirty = true;
                }

                ui.add_space(4.0);
                if ui
                    .checkbox(
                        &mut draft.preset_enabled,
                        strings.pick(
                            "Scheduled game profile",
                            "Zamanlanmış oyun profili",
                            "Расписание игрового профиля",
                        ),
                    )
                    .changed()
                {
                    draft.dirty = true;
                }
                if draft.preset_enabled {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(strings.pick("Start", "Başlangıç", "Начало")).size(10.5),
                        );
                        if ui
                            .add(
                                egui::DragValue::new(&mut draft.preset_start)
                                    .range(0..=23)
                                    .suffix(":00"),
                            )
                            .changed()
                        {
                            draft.dirty = true;
                        }
                        ui.label(RichText::new(strings.pick("End", "Bitiş", "Конец")).size(10.5));
                        if ui
                            .add(
                                egui::DragValue::new(&mut draft.preset_end)
                                    .range(0..=23)
                                    .suffix(":00"),
                            )
                            .changed()
                        {
                            draft.dirty = true;
                        }
                    });
                    ui.label(
                        RichText::new(strings.pick(
                            "During the scheduled window the selected game list is used.",
                            "Zamanlanmış aralıkta seçili oyun listesi kullanılır.",
                            "В заданном окне используется выбранный список игр.",
                        ))
                        .size(9.5)
                        .color(muted(ui)),
                    );
                    if !detail.preset_games.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "{} {}",
                                detail.preset_games.len(),
                                strings.games_count_unit
                            ))
                            .size(9.5)
                            .color(muted(ui)),
                        );
                    }
                }
            },
        );

        ui.horizontal_wrapped(|ui| {
            if !self.delete_confirm {
                if icons::button(
                    ui,
                    Icon::Trash,
                    strings.pick("Delete account", "Hesabı sil", "Удалить аккаунт"),
                    theme::danger(ui),
                ) {
                    self.delete_confirm = true;
                }
            } else {
                ui.label(
                    RichText::new(strings.pick(
                        "Delete this account?",
                        "Bu hesap silinsin mi?",
                        "Удалить этот аккаунт?",
                    ))
                    .size(10.5)
                    .color(theme::danger(ui)),
                );
                if icons::button(
                    ui,
                    Icon::Check,
                    strings.pick("Confirm", "Onayla", "Подтвердить"),
                    theme::danger(ui),
                ) {
                    match crate::delete_account(id) {
                        Ok(()) => {
                            self.delete_confirm = false;
                            go_back = true;
                        }
                        Err(error) => push_log(&self.log, error),
                    }
                }
                if ui
                    .button(strings.pick("Cancel", "İptal", "Отмена"))
                    .clicked()
                {
                    self.delete_confirm = false;
                }
            }
        });
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            if action_button(
                ui,
                strings.pick("Save", "Kaydet", "Сохранить"),
                theme::success(ui),
            ) {
                save_requested = true;
            }
            if ui.button(strings.btn_cancel).clicked() {
                go_back = true;
            }
        });
        ui.add_space(8.0);

        self.detail_draft = Some(draft);

        if refresh_library {
            crate::refresh_owned_games(id);
            push_log(
                &self.log,
                strings.pick(
                    "Loading the Steam library...",
                    "Steam kütüphanesi yükleniyor...",
                    "Загрузка библиотеки Steam...",
                ),
            );
        }

        if go_back {
            self.selected_account = None;
            self.detail_draft = None;
            return;
        }

        if save_requested {
            if let Some(draft) = self.detail_draft.as_ref() {
                if draft.dirty {
                    let presence = crate::save_account_presence(
                        draft.id,
                        draft.custom_title.trim().to_string(),
                        draft.persona_state,
                        draft.games.clone(),
                    );
                    let extras = crate::save_account_extra(
                        draft.id,
                        Some(draft.proxy.clone()),
                        Some(draft.backup_proxy.clone()),
                        draft.preset_enabled,
                        if draft.preset_enabled {
                            draft.games.clone()
                        } else {
                            Vec::new()
                        },
                        draft.preset_start,
                        draft.preset_end,
                    );
                    let creds = crate::save_account_credentials(
                        draft.id,
                        if draft.shared_secret.trim().is_empty() {
                            None
                        } else {
                            Some(draft.shared_secret.clone())
                        },
                        if draft.identity_secret.trim().is_empty() {
                            None
                        } else {
                            Some(draft.identity_secret.clone())
                        },
                        draft.afk_reply.clone(),
                    );
                    match presence.and(extras).and(creds) {
                        Ok(()) => {
                            if let Some(draft) = self.detail_draft.as_mut() {
                                draft.dirty = false;
                            }
                            push_log(
                                &self.log,
                                strings.pick(
                                    "Account settings saved.",
                                    "Hesap ayarları kaydedildi.",
                                    "Настройки аккаунта сохранены.",
                                ),
                            );
                        }
                        Err(error) => push_log(
                            &self.log,
                            format!(
                                "{}{error}",
                                strings.pick(
                                    "Save error: ",
                                    "Kaydetme hatası: ",
                                    "Ошибка сохранения: "
                                )
                            ),
                        ),
                    }
                }
            }
        }
    }

    fn drops_tab(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let accounts = crate::account_views();
        let busy = crate::busy_state().drops;
        let mut action: Option<Action> = None;
        let mut changed = false;

        ui.label(
            RichText::new(strings.active_drops_title)
                .size(20.0)
                .strong(),
        );
        ui.add_space(4.0);

        if accounts.is_empty() {
            section(
                ui,
                "drops",
                Icon::Drop,
                strings.active_drops_title,
                true,
                |ui| {
                    ui.label(RichText::new(strings.no_accounts).strong());
                    ui.label(
                        RichText::new(strings.no_accounts_hint)
                            .size(11.0)
                            .color(muted(ui)),
                    );
                },
            );
            return;
        }

        if self.drops_account.is_none()
            || !accounts
                .iter()
                .any(|account| Some(account.id) == self.drops_account)
        {
            self.drops_account = accounts.first().map(|account| account.id);
        }
        let selected_id = self.drops_account.unwrap_or(accounts[0].id);
        let selected_name = accounts
            .iter()
            .find(|account| account.id == selected_id)
            .map(|account| account.username.clone())
            .unwrap_or_default();
        let steam_id = accounts
            .iter()
            .find(|account| account.id == selected_id)
            .map(|account| account.steam_id)
            .unwrap_or(0);

        ui.horizontal_wrapped(|ui| {
            for account in &accounts {
                let selected = account.id == selected_id;
                if ui.selectable_label(selected, &account.username).clicked() && !selected {
                    self.drops_account = Some(account.id);
                }
            }
        });

        let drops = crate::active_drops(steam_id);
        let current_games = crate::account_detail(selected_id)
            .map(|detail| detail.games)
            .unwrap_or_default();
        let currency = self.settings.display_currency;

        // Steam does not expose a per-game figure, so estimate it from the
        // prices already cached for this account's trading cards of that game.
        let mut price_by_game: HashMap<String, (f64, u32)> = HashMap::new();
        let mut card_price_sum = 0.0_f64;
        let mut card_price_count = 0_u32;
        for item in crate::inventory_items(steam_id) {
            if let Some(price) = item.market_price {
                if price > 0.0 {
                    if item.app_id == 753 {
                        card_price_sum += price;
                        card_price_count += 1;
                    }
                    let entry = price_by_game
                        .entry(item.game_name.to_lowercase())
                        .or_insert((0.0, 0));
                    entry.0 += price;
                    entry.1 += 1;
                }
            }
        }
        // When a game has no owned cards yet, fall back to this account's
        // average card price (and then the fleet average) so the estimate is
        // still shown instead of a blank row.
        let account_card_avg = (card_price_count > 0)
            .then(|| card_price_sum / f64::from(card_price_count));
        let fallback_card_avg = account_card_avg.or_else(|| {
            let mut sum = 0.0_f64;
            let mut count = 0_u32;
            for account in &accounts {
                for item in crate::inventory_items(account.steam_id) {
                    if item.app_id == 753 {
                        if let Some(price) = item.market_price {
                            if price > 0.0 {
                                sum += price;
                                count += 1;
                            }
                        }
                    }
                }
            }
            (count > 0).then(|| sum / f64::from(count))
        });
        let estimate_for = |name: &str, remaining: u32| -> Option<f64> {
            let cards = f64::from(remaining);
            price_by_game
                .get(&name.to_lowercase())
                .map(|(sum, count)| (sum / f64::from(*count)) * cards)
                .or_else(|| fallback_card_avg.map(|avg| avg * cards))
        };
        let total_estimate: f64 = drops
            .iter()
            .filter_map(|drop| estimate_for(&drop.name, drop.remaining_cards))
            .sum();
        let priced_games = drops
            .iter()
            .filter(|drop| estimate_for(&drop.name, drop.remaining_cards).is_some())
            .count();

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let label = if busy {
                strings.pick("Scanning...", "Taranıyor...", "Сканирование...")
            } else {
                strings.pick("Scan drops", "Dropları tara", "Сканировать")
            };
            if ui.add_enabled(!busy, egui::Button::new(label)).clicked() {
                action = Some(Action::ScanDrops);
            }
            let addable = drops
                .iter()
                .filter(|drop| {
                    drop.remaining_cards > 0
                        && !current_games.iter().any(|game| game.app_id == drop.app_id)
                })
                .count();
            let add_label = format!(
                "{} ({addable})",
                strings.pick("Add all drops", "Tüm dropları ekle", "Добавить все дропы")
            );
            if ui
                .add_enabled(addable > 0, egui::Button::new(add_label))
                .clicked()
            {
                if let Some(detail) = crate::account_detail(selected_id) {
                    let mut games = detail.games.clone();
                    let mut added = 0usize;
                    for drop in &drops {
                        if drop.remaining_cards > 0
                            && !games.iter().any(|game| game.app_id == drop.app_id)
                        {
                            games.push(GameEntry::new(drop.app_id, drop.name.clone()));
                            added += 1;
                        }
                    }
                    if added == 0 {
                        push_log(
                            &self.log,
                            strings.pick(
                                "No new drop games to add.",
                                "Eklenecek yeni drop oyunu yok.",
                                "Нет новых игр с дропами.",
                            ),
                        );
                    } else {
                        match crate::save_account_presence(
                            selected_id,
                            detail.custom_title.clone(),
                            detail.persona_state,
                            games,
                        ) {
                            Ok(()) => push_log(
                                &self.log,
                                format!(
                                    "{} {added} {}",
                                    strings.pick("Added", "Eklendi", "Добавлено"),
                                    strings.pick("drop games to", "drop oyunu:", "игр с дропами:"),
                                ) + " "
                                    + &selected_name,
                            ),
                            Err(error) => push_log(&self.log, error),
                        }
                    }
                }
            }
            if busy {
                ui.spinner();
            }
        });

        ui.add_space(8.0);
        section(
            ui,
            "drop_settings",
            Icon::Gift,
            strings.pick("Drop settings", "Drop ayarları", "Настройки дропа"),
            false,
            |ui| {
                let response = ui.checkbox(
                    &mut self.settings.card_drop_tracking,
                    strings.opt_card_drop_tracking,
                );
                if response.changed() {
                    changed = true;
                }
                let response = ui.checkbox(
                    &mut self.settings.auto_switch_drops,
                    strings.pick(
                        "Switch to the next game when cards run out",
                        "Kartlar bitince sonraki oyuna geç",
                        "Переключать игру, когда карты закончились",
                    ),
                );
                if response.changed() {
                    changed = true;
                }
                let response = ui.checkbox(
                    &mut self.settings.auto_claim_free_games,
                    strings.pick(
                        "Auto-claim free games",
                        "Ücretsiz oyunları otomatik al",
                        "Авто-получение бесплатных игр",
                    ),
                );
                if response.changed() {
                    changed = true;
                }
                if self.settings.auto_claim_free_games {
                    ui.spacing_mut().slider_width = (ui.available_width() - 70.0).max(90.0);
                    let response = ui.add(
                        egui::Slider::new(&mut self.settings.auto_claim_interval_mins, 30..=720)
                            .suffix(" min"),
                    );
                    if response.changed() {
                        changed = true;
                    }
                }
                let response = ui.checkbox(
                    &mut self.settings.auto_send_drops_to_main,
                    strings.pick(
                        "Send dropped cards to the main account",
                        "Düşen kartları ana hesaba gönder",
                        "Отправлять выпавшие карты на основной аккаунт",
                    ),
                );
                if response.changed() {
                    changed = true;
                }
                if self.settings.auto_send_drops_to_main {
                    ui.label(
                        RichText::new(strings.mobile_2fa_notice)
                            .size(10.0)
                            .color(theme::warning(ui)),
                    );
                }
            },
        );

        ui.add_space(8.0);
        section(
            ui,
            "drops",
            Icon::Drop,
            strings.active_drops_title,
            true,
            |ui| {
                let queued = drops
                    .iter()
                    .filter(|drop| current_games.iter().any(|game| game.app_id == drop.app_id))
                    .count();
                let pending = drops.len().saturating_sub(queued);
                ui.horizontal_wrapped(|ui| {
                    for (filter, label, count) in [
                        (
                            DropsFilter::All,
                            strings.pick("All", "Tümü", "Все"),
                            drops.len(),
                        ),
                        (
                            DropsFilter::Queued,
                            strings.pick("Queued", "Kuyrukta", "В очереди"),
                            queued,
                        ),
                        (
                            DropsFilter::Pending,
                            strings.pick("Pending", "Bekleyen", "Ожидают"),
                            pending,
                        ),
                    ] {
                        if ui
                            .selectable_label(
                                self.drops_filter == filter,
                                format!("{label} ({count})"),
                            )
                            .clicked()
                        {
                            self.drops_filter = filter;
                        }
                    }
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&selected_name).strong());
                    if let Some(cards) = accounts
                        .iter()
                        .find(|account| account.id == selected_id)
                        .and_then(|account| account.card_count)
                    {
                        icons::label_inline(
                            ui,
                            Icon::Card,
                            &format!("{cards} {}", strings.pick("cards", "kart", "карт")),
                            10.5,
                            muted(ui),
                        );
                    }
                    if priced_games > 0 {
                        icons::label_inline(
                            ui,
                            Icon::Coin,
                            &format!("≈ {}", currency.format_usd(total_estimate)),
                            10.5,
                            theme::success(ui),
                        );
                    }
                });

                if drops.is_empty() {
                    ui.label(
                        RichText::new(strings.pick(
                            "No cached drops. Run a scan.",
                            "Önbellekte drop yok. Tarama başlatın.",
                            "Нет кэшированных дропов. Запустите сканирование.",
                        ))
                        .size(11.0)
                        .color(muted(ui)),
                    );
                } else {
                    let filtered: Vec<_> = drops
                        .iter()
                        .filter(|drop| {
                            let is_queued =
                                current_games.iter().any(|game| game.app_id == drop.app_id);
                            match self.drops_filter {
                                DropsFilter::Queued if !is_queued => false,
                                DropsFilter::Pending if is_queued => false,
                                _ => true,
                            }
                        })
                        .collect();
                    if filtered.is_empty() {
                        ui.label(
                            RichText::new(strings.pick(
                                "Nothing in this filter.",
                                "Bu filtrede sonuç yok.",
                                "В этом фильтре пусто.",
                            ))
                            .size(10.5)
                            .color(muted(ui)),
                        );
                    }
                    for drop in filtered {
                        let is_queued = current_games.iter().any(|game| game.app_id == drop.app_id);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&drop.name).size(11.0));
                            pill(
                                ui,
                                if is_queued {
                                    strings.pick("Queued", "Kuyrukta", "В очереди")
                                } else {
                                    strings.pick("Pending", "Bekliyor", "Ожидает")
                                },
                                if is_queued {
                                    theme::success(ui)
                                } else {
                                    theme::warning(ui)
                                },
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} {}",
                                    drop.remaining_cards, strings.badge_cards_left
                                ))
                                .size(10.5)
                                .color(theme::warning(ui)),
                            );
                            if let Some(value) =
                                estimate_for(&drop.name, drop.remaining_cards)
                            {
                                ui.label(
                                    RichText::new(format!("≈ {}", currency.format_usd(value)))
                                        .size(10.5)
                                        .color(theme::success(ui)),
                                );
                            }
                        });
                    }
                }
            },
        );

        let recent_drops = supbooster_core::inventory::get_recent_card_drops();
        if !recent_drops.is_empty() {
            ui.add_space(8.0);
            section(
                ui,
                "drops_recent",
                Icon::Star,
                strings.pick(
                    "Recent card drops",
                    "Son kart düşmeleri",
                    "Последние выпадения карт",
                ),
                false,
                |ui| {
                    for drop in recent_drops.iter().rev().take(12) {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&drop.card_name).size(11.0).strong());
                            ui.label(RichText::new(&drop.game_name).size(10.5).color(muted(ui)));
                            ui.label(
                                RichText::new(&drop.username)
                                    .size(10.5)
                                    .color(ui.visuals().selection.bg_fill),
                            );
                            if !drop.market_price.is_empty() {
                                ui.label(
                                    RichText::new(&drop.market_price)
                                        .size(10.5)
                                        .color(theme::success(ui)),
                                );
                            }
                            ui.label(RichText::new(&drop.timestamp).size(9.5).color(muted(ui)));
                        });
                    }
                },
            );
        }

        if let Some(action) = action {
            self.run_action(action, ui.ctx());
        }
        if changed {
            self.mark_dirty();
        }
    }

    fn inventory_tab(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let accounts = crate::account_views();
        let busy = crate::busy_state();
        let currency = self.settings.display_currency;

        let page_title = strings.pick("Inventory", "Envanter", "Инвентарь");
        ui.label(RichText::new(page_title).size(20.0).strong());
        ui.add_space(4.0);

        if accounts.is_empty() {
            section(ui, "inventory", Icon::Box, page_title, true, |ui| {
                ui.label(RichText::new(strings.no_accounts).strong());
                ui.label(
                    RichText::new(strings.no_accounts_hint)
                        .size(11.0)
                        .color(muted(ui)),
                );
            });
            return;
        }

        let selected_id = self
            .inventory_account
            .filter(|id| accounts.iter().any(|account| account.id == *id))
            .unwrap_or(accounts[0].id);
        self.inventory_account = Some(selected_id);

        let selected_account = accounts.iter().find(|account| account.id == selected_id);
        let steam_id = selected_account
            .map(|account| account.steam_id)
            .unwrap_or(0);
        let selected_name = selected_account
            .map(|account| account.username.clone())
            .unwrap_or_default();

        ui.horizontal_wrapped(|ui| {
            for account in &accounts {
                let selected = account.id == selected_id;
                if ui.selectable_label(selected, &account.username).clicked() && !selected {
                    self.inventory_account = Some(account.id);
                    self.inventory_game = None;
                    self.inventory_selected.clear();
                }
            }
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let label = if busy.items {
                strings.pick("Refreshing...", "Yenileniyor...", "Обновление...")
            } else {
                strings.btn_refresh_inventory
            };
            if ui
                .add_enabled(!busy.items && steam_id > 0, egui::Button::new(label))
                .clicked()
            {
                crate::refresh_account_inventory(selected_id);
                push_log(
                    &self.log,
                    format!(
                        "{}{selected_name}",
                        strings.pick(
                            "Inventory refresh started: ",
                            "Envanter yenilemesi başlatıldı: ",
                            "Обновление инвентаря запущено: "
                        )
                    ),
                );
            }
            if busy.items {
                ui.spinner();
            }
            if let Some((done, total)) = supbooster_core::inventory::get_price_refresh_progress() {
                ui.label(
                    RichText::new(format!(
                        "{} {done}/{total}",
                        strings.pick("Prices", "Fiyatlar", "Цены")
                    ))
                    .size(10.5)
                    .color(theme::warning(ui)),
                );
            }
        });
        if let Some(minutes) = supbooster_core::inventory::market_rate_limit_minutes_remaining() {
            ui.label(
                RichText::new(format!(
                    "{} {minutes} min",
                    strings.pick(
                        "Steam Market rate limit:",
                        "Steam Market sınırı:",
                        "Лимит Steam Market:"
                    )
                ))
                .size(10.0)
                .color(theme::danger(ui)),
            );
        }

        if let Some(account) = accounts.iter().find(|account| account.id == selected_id) {
            if let Some(last) = &account.last_checked {
                ui.label(
                    RichText::new(format!(
                        "{} {last}",
                        strings.pick("Last check:", "Son kontrol:", "Проверено:")
                    ))
                    .size(10.0)
                    .color(muted(ui)),
                );
            }
        }

        let items = crate::inventory_items(steam_id);
        let marketable_count = items.iter().filter(|item| item.marketable).count();
        let cards_count = items.iter().filter(|item| item.app_id == 753).count();
        let items_unit = strings.pick("items", "eşya", "предм.");
        let mut games: Vec<String> = items
            .iter()
            .map(|item| item.game_name.trim().to_string())
            .filter(|game| !game.is_empty())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        games.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
        if let Some(selected) = &self.inventory_game {
            if !games.iter().any(|game| game == selected) {
                self.inventory_game = None;
            }
        }

        ui.add_space(6.0);
        section(
            ui,
            "inventory_items",
            Icon::Box,
            strings.pick("Items", "Eşyalar", "Предметы"),
            true,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    let filters = [
                        (
                            InventoryFilter::All,
                            format!("{} ({})", strings.pick("All", "Tümü", "Все"), items.len()),
                        ),
                        (
                            InventoryFilter::Cards,
                            format!(
                                "{} ({})",
                                strings.pick("Cards", "Kartlar", "Карты"),
                                cards_count
                            ),
                        ),
                        (
                            InventoryFilter::Marketable,
                            format!(
                                "{} ({})",
                                strings.pick("Marketable", "Satılabilir", "Продаваемые"),
                                marketable_count
                            ),
                        ),
                    ];
                    for (filter, text) in filters {
                        if ui
                            .selectable_label(self.inventory_filter == filter, text)
                            .clicked()
                        {
                            self.inventory_filter = filter;
                        }
                    }
                });

                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.inventory_search)
                            .hint_text(strings.pick(
                                "Search item, game or market name...",
                                "Eşya, oyun veya market adı ara...",
                                "Поиск предмета, игры или рынка...",
                            ))
                            .desired_width(f32::INFINITY),
                    );
                });

                let all_games_label = strings.pick("All games", "Tüm oyunlar", "Все игры");
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("inventory_game_filter")
                        .width(150.0)
                        .selected_text(self.inventory_game.as_deref().unwrap_or(all_games_label))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.inventory_game, None, all_games_label);
                            for game in &games {
                                ui.selectable_value(
                                    &mut self.inventory_game,
                                    Some(game.clone()),
                                    game,
                                );
                            }
                        });

                    let sort_label = |sort: InventorySort| -> &str {
                        match sort {
                            InventorySort::GameAsc => {
                                strings.pick("Game (A-Z)", "Oyun (A-Z)", "Игра (А-Я)")
                            }
                            InventorySort::NameAsc => {
                                strings.pick("Name (A-Z)", "İsim (A-Z)", "Название (А-Я)")
                            }
                            InventorySort::PriceDesc => strings.pick(
                                "Price (High-Low)",
                                "Fiyat (Yüksek-Düşük)",
                                "Цена (по убыванию)",
                            ),
                            InventorySort::PriceAsc => strings.pick(
                                "Price (Low-High)",
                                "Fiyat (Düşük-Yüksek)",
                                "Цена (по возрастанию)",
                            ),
                            InventorySort::AmountDesc => {
                                strings.pick("Amount", "Miktar", "Количество")
                            }
                        }
                    };
                    egui::ComboBox::from_id_salt("inventory_sort_combo")
                        .width(140.0)
                        .selected_text(sort_label(self.inventory_sort))
                        .show_ui(ui, |ui| {
                            for option in [
                                InventorySort::GameAsc,
                                InventorySort::NameAsc,
                                InventorySort::PriceDesc,
                                InventorySort::PriceAsc,
                                InventorySort::AmountDesc,
                            ] {
                                ui.selectable_value(
                                    &mut self.inventory_sort,
                                    option,
                                    sort_label(option),
                                );
                            }
                        });
                });

                if items.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(strings.pick(
                            "No cached inventory items yet. Tap Refresh to load the account inventory.",
                            "Henüz önbellekte eşya yok. Envanteri yüklemek için Yenile'ye dokunun.",
                            "В кэше нет предметов. Нажмите «Обновить», чтобы загрузить инвентарь.",
                        ))
                        .size(11.0)
                        .color(muted(ui)),
                    );
                    return;
                }

                let query = self.inventory_search.trim().to_lowercase();
                let game_filter = self.inventory_game.clone();
                let filter = self.inventory_filter;
                let mut filtered: Vec<&InventoryItem> = items
                    .iter()
                    .filter(|item| {
                        let matches_filter = match filter {
                            InventoryFilter::All => true,
                            InventoryFilter::Cards => item.app_id == 753,
                            InventoryFilter::Marketable => item.marketable,
                        };
                        let matches_game = game_filter
                            .as_ref()
                            .map(|game| &item.game_name == game)
                            .unwrap_or(true);
                        let matches_query = query.is_empty()
                            || item.name.to_lowercase().contains(&query)
                            || item.market_hash_name.to_lowercase().contains(&query)
                            || item.game_name.to_lowercase().contains(&query);
                        matches_filter && matches_game && matches_query
                    })
                    .collect();

                match self.inventory_sort {
                    InventorySort::GameAsc => filtered.sort_by(|a, b| {
                        a.game_name
                            .to_lowercase()
                            .cmp(&b.game_name.to_lowercase())
                            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                    }),
                    InventorySort::NameAsc => {
                        filtered.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                    }
                    InventorySort::PriceDesc => filtered.sort_by(|a, b| {
                        b.market_price
                            .unwrap_or(0.0)
                            .partial_cmp(&a.market_price.unwrap_or(0.0))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    }),
                    InventorySort::PriceAsc => filtered.sort_by(|a, b| {
                        a.market_price
                            .unwrap_or(0.0)
                            .partial_cmp(&b.market_price.unwrap_or(0.0))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    }),
                    InventorySort::AmountDesc => filtered.sort_by(|a, b| b.amount.cmp(&a.amount)),
                }

                let total_value: f64 = filtered.iter().filter_map(|item| item.market_price).sum();
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} {} · {} {}",
                            filtered.len(),
                            items_unit,
                            marketable_count,
                            strings.pick("marketable", "satılabilir", "продаётся")
                        ))
                        .size(10.5)
                        .color(muted(ui)),
                    );
                    if total_value > 0.0 {
                        ui.horizontal(|ui| {
                            icons::icon(ui, Icon::Coin, 11.0, theme::warning(ui));
                            ui.label(
                                RichText::new(format!("≈ {}", currency.format_usd(total_value)))
                                    .size(10.5)
                                    .color(theme::success(ui)),
                            );
                        });
                    }
                });

                let all_visible_ids: Vec<String> =
                    filtered.iter().map(|item| item.asset_id.clone()).collect();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .small_button(strings.pick("Select all", "Tümünü seç", "Выбрать все"))
                        .clicked()
                    {
                        for id in &all_visible_ids {
                            self.inventory_selected.insert(id.clone());
                        }
                    }
                    if ui
                        .small_button(strings.pick("Clear", "Temizle", "Очистить"))
                        .clicked()
                    {
                        self.inventory_selected.clear();
                    }
                    let candidates = supbooster_core::inventory::find_auto_sell_candidates(
                        steam_id,
                        &self.settings,
                    )
                    .len();
                    let label = format!(
                        "{} ({candidates})",
                        strings.pick("Smart auto-sell", "Akıllı auto-sell", "Умная автопродажа")
                    );
                    if ui
                        .add_enabled(candidates > 0, egui::Button::new(label).small())
                        .clicked()
                    {
                        match crate::smart_auto_sell(selected_id) {
                            Ok(()) => push_log(
                                &self.log,
                                strings.pick(
                                    "Smart auto-sell started.",
                                    "Akıllı auto-sell başlatıldı.",
                                    "Автопродажа запущена.",
                                ),
                            ),
                            Err(error) => push_log(&self.log, error),
                        }
                    }
                });

                if filtered.is_empty() {
                    ui.label(
                        RichText::new(strings.pick(
                            "No items match the current filters.",
                            "Mevcut filtrelerle eşleşen eşya yok.",
                            "Нет предметов по текущим фильтрам.",
                        ))
                        .size(11.0)
                        .color(muted(ui)),
                    );
                    return;
                }

                let shown = filtered.len().min(120);
                ui.label(
                    RichText::new(format!("{shown} / {}", filtered.len()))
                        .size(9.5)
                        .color(muted(ui)),
                );
                let mut last_game = String::new();
                for item in filtered.iter().take(shown) {
                    if self.inventory_sort == InventorySort::GameAsc && item.game_name != last_game
                    {
                        last_game = item.game_name.clone();
                        let count = filtered
                            .iter()
                            .filter(|other| other.game_name == last_game)
                            .count();
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("{}  ({count})", last_game))
                                .size(11.0)
                                .strong()
                                .color(accent(ui)),
                        );
                    }
                    let mut checked = self.inventory_selected.contains(&item.asset_id);
                    let row = ui.horizontal_wrapped(|ui| {
                        if ui.checkbox(&mut checked, "").changed() {
                            if checked {
                                self.inventory_selected.insert(item.asset_id.clone());
                            } else {
                                self.inventory_selected.remove(&item.asset_id);
                            }
                        }
                        let icon_kind = if item.app_id == 753 {
                            Icon::Card
                        } else {
                            Icon::Box
                        };
                        icons::icon(
                            ui,
                            icon_kind,
                            12.0,
                            if item.marketable {
                                accent(ui)
                            } else {
                                muted(ui)
                            },
                        );
                        ui.label(RichText::new(&item.name).size(11.0));
                        if item.amount > 1 {
                            ui.label(
                                RichText::new(format!("×{}", item.amount))
                                    .size(10.5)
                                    .color(theme::warning(ui)),
                            );
                        }
                        if item.marketable {
                            ui.label(
                                RichText::new(strings.pick(
                                    "marketable",
                                    "satılabilir",
                                    "продаётся",
                                ))
                                .size(9.5)
                                .color(theme::success(ui)),
                            );
                        }
                        if item.tradable {
                            ui.label(
                                RichText::new(strings.pick("tradable", "takas", "обмен"))
                                    .size(9.5)
                                    .color(accent(ui)),
                            );
                        }
                    });
                    row.response.context_menu(|ui| {
                        let raw_name = if item.market_hash_name.trim().is_empty() {
                            &item.name
                        } else {
                            &item.market_hash_name
                        };
                        let key = supbooster_core::trade_rules::normalize_rule_key(raw_name);
                        if !key.is_empty() {
                            let name_locked = self
                                .settings
                                .locked_market_hash_names
                                .iter()
                                .any(|name| name.eq_ignore_ascii_case(&key));
                            let label = if name_locked {
                                strings.pick(
                                    "Unlock item name",
                                    "Eşya adı kilidini aç",
                                    "Разблокировать имя",
                                )
                            } else {
                                strings.pick(
                                    "Lock item name",
                                    "Eşya adını kilitle",
                                    "Заблокировать имя",
                                )
                            };
                            if ui.button(label).clicked() {
                                supbooster_core::trade_rules::toggle_locked_name(
                                    &mut self.settings,
                                    raw_name,
                                );
                                self.mark_dirty();
                            }
                            let whitelisted = self
                                .settings
                                .whitelist_market_hash_names
                                .iter()
                                .any(|name| name.eq_ignore_ascii_case(&key));
                            let label = if whitelisted {
                                strings.pick(
                                    "Remove from whitelist",
                                    "Beyaz listeden çıkar",
                                    "Убрать из белого списка",
                                )
                            } else {
                                strings.pick(
                                    "Add to whitelist",
                                    "Beyaz listeye ekle",
                                    "В белый список",
                                )
                            };
                            if ui.button(label).clicked() {
                                supbooster_core::trade_rules::toggle_whitelist_name(
                                    &mut self.settings,
                                    raw_name,
                                );
                                self.mark_dirty();
                            }
                        }
                        let asset_locked = self
                            .settings
                            .locked_asset_ids
                            .iter()
                            .any(|asset| asset == &item.asset_id);
                        let label = if asset_locked {
                            strings.pick(
                                "Unlock this copy",
                                "Bu kopyanın kilidini aç",
                                "Разблокировать копию",
                            )
                        } else {
                            strings.pick(
                                "Lock this copy",
                                "Bu kopyayı kilitle",
                                "Заблокировать копию",
                            )
                        };
                        if ui.button(label).clicked() {
                            if asset_locked {
                                self.settings
                                    .locked_asset_ids
                                    .retain(|asset| asset != &item.asset_id);
                            } else {
                                self.settings.locked_asset_ids.push(item.asset_id.clone());
                            }
                            self.mark_dirty();
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if let Some(price) = item.market_price {
                            ui.label(
                                RichText::new(currency.format_usd(price))
                                    .size(10.0)
                                    .color(theme::success(ui)),
                            );
                        }
                        if let Some(net) = item.user_receives {
                            ui.label(
                                RichText::new(format!("net {}", currency.format_usd(net)))
                                    .size(9.5)
                                    .color(muted(ui)),
                            );
                        }
                        let (rect, response) =
                            ui.allocate_exact_size(Vec2::splat(13.0), egui::Sense::click());
                        icons::paint(ui, Icon::Chart, rect, muted(ui));
                        if response.clicked() {
                            self.inventory_history = Some(item.market_hash_name.clone());
                        }
                    });
                }

                let selected_items: Vec<&InventoryItem> = filtered
                    .iter()
                    .copied()
                    .filter(|item| self.inventory_selected.contains(&item.asset_id))
                    .collect();
                if !selected_items.is_empty() {
                    let strategy = self.inventory_sell_strategy;
                    let offset = self.inventory_sell_offset;
                    let gross: f64 = selected_items
                        .iter()
                        .filter_map(|item| {
                            item.market_price
                                .map(|price| strategy.compute_price(price, offset))
                        })
                        .sum();
                    let net: f64 = selected_items
                        .iter()
                        .filter_map(|item| {
                            item.market_price.map(|price| {
                                supbooster_core::inventory::calculate_seller_receives(
                                    strategy.compute_price(price, offset),
                                )
                            })
                        })
                        .sum();

                    egui::Frame::none()
                        .fill(Color32::from_rgba_unmultiplied(
                            accent(ui).r(),
                            accent(ui).g(),
                            accent(ui).b(),
                            20,
                        ))
                        .stroke(Stroke::new(1.0_f32, accent(ui)))
                        .rounding(10.0)
                        .inner_margin(egui::Margin::symmetric(9.0, 7.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{}: {}",
                                        strings.pick("Selected", "Seçili", "Выбрано"),
                                        selected_items.len()
                                    ))
                                    .size(11.0)
                                    .strong(),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "{} {}",
                                        strings.pick("gross", "brüt", "валовой"),
                                        currency.format_usd(gross)
                                    ))
                                    .size(10.0)
                                    .color(theme::warning(ui)),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "{} {}",
                                        strings.pick("net", "net", "чистый"),
                                        currency.format_usd(net)
                                    ))
                                    .size(10.0)
                                    .color(theme::success(ui)),
                                );
                            });
                            ui.horizontal_wrapped(|ui| {
                                let strategy_label = |value: SellStrategy| -> &str {
                                    match value {
                                        SellStrategy::Undercut => {
                                            strings.pick("Undercut", "Altına kır", "Ниже рынка")
                                        }
                                        SellStrategy::QuickSell => {
                                            strings.pick("Quick sell", "Hızlı sat", "Быстро")
                                        }
                                        SellStrategy::MarketPrice => strings.pick(
                                            "Market price",
                                            "Pazar fiyatı",
                                            "Цена рынка",
                                        ),
                                        SellStrategy::CustomOffset => strings.pick(
                                            "Custom offset",
                                            "Özel ofset",
                                            "Свой отступ",
                                        ),
                                        SellStrategy::HighestBuyOrder => strings.pick(
                                            "Highest buy order",
                                            "En yüksek alım",
                                            "Лучший ордер",
                                        ),
                                    }
                                };
                                egui::ComboBox::from_id_salt("inventory_sell_strategy")
                                    .width(150.0)
                                    .selected_text(strategy_label(self.inventory_sell_strategy))
                                    .show_ui(ui, |ui| {
                                        for option in [
                                            SellStrategy::Undercut,
                                            SellStrategy::QuickSell,
                                            SellStrategy::MarketPrice,
                                            SellStrategy::CustomOffset,
                                            SellStrategy::HighestBuyOrder,
                                        ] {
                                            ui.selectable_value(
                                                &mut self.inventory_sell_strategy,
                                                option,
                                                strategy_label(option),
                                            );
                                        }
                                    });
                                if self.inventory_sell_strategy == SellStrategy::CustomOffset {
                                    ui.add(
                                        egui::DragValue::new(&mut self.inventory_sell_offset)
                                            .range(-95.0..=95.0)
                                            .speed(0.5)
                                            .suffix(" %"),
                                    );
                                }
                            });
                            if self.inventory_sell_confirm {
                                ui.label(
                                    RichText::new(format!(
                                        "{} {}?",
                                        strings.pick(
                                            "Sell these items now:",
                                            "Bu eşyalar şimdi satılsın:",
                                            "Продать эти предметы:"
                                        ),
                                        selected_items.len()
                                    ))
                                    .size(10.5)
                                    .color(theme::warning(ui)),
                                );
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .button(strings.pick("Confirm", "Onayla", "Подтвердить"))
                                        .clicked()
                                    {
                                        let ids: Vec<String> = selected_items
                                            .iter()
                                            .map(|item| item.asset_id.clone())
                                            .collect();
                                        match crate::sell_selected(
                                            selected_id,
                                            ids,
                                            self.inventory_sell_strategy,
                                            self.inventory_sell_offset,
                                        ) {
                                            Ok(()) => push_log(
                                                &self.log,
                                                strings.pick(
                                                    "Selling selected items...",
                                                    "Seçili eşyalar satılıyor...",
                                                    "Продажа выбранных...",
                                                ),
                                            ),
                                            Err(error) => push_log(&self.log, error),
                                        }
                                        self.inventory_sell_confirm = false;
                                        self.inventory_selected.clear();
                                    }
                                    if ui
                                        .button(strings.pick("Cancel", "İptal", "Отмена"))
                                        .clicked()
                                    {
                                        self.inventory_sell_confirm = false;
                                    }
                                });
                            } else {
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .button(strings.pick(
                                            "Sell selected",
                                            "Seçilenleri sat",
                                            "Продать выбранные",
                                        ))
                                        .clicked()
                                    {
                                        self.inventory_sell_confirm = true;
                                    }
                                    if ui
                                        .button(strings.pick(
                                            "Clear selection",
                                            "Seçimi temizle",
                                            "Снять выбор",
                                        ))
                                        .clicked()
                                    {
                                        self.inventory_selected.clear();
                                    }
                                });
                            }
                        });
                }
            },
        );

        // Steam Market: active listings, duplicate selling and price history.
        ui.add_space(8.0);
        let (listings, market_message, listings_busy) = crate::market_listings();
        let mut load_listings = false;
        let mut cancel_listing: Option<String> = None;
        let mut sell_duplicates = false;
        section(
            ui,
            "market_listings",
            Icon::Chart,
            strings.pick(
                "Active market listings",
                "Aktif market ilanları",
                "Активные лоты",
            ),
            false,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    let label = if listings_busy {
                        strings.pick("Loading...", "Yükleniyor...", "Загрузка...")
                    } else {
                        strings.pick("Load listings", "İlanları yükle", "Загрузить лоты")
                    };
                    if ui
                        .add_enabled(!listings_busy, egui::Button::new(label))
                        .clicked()
                    {
                        load_listings = true;
                    }
                    if listings_busy {
                        ui.spinner();
                    }
                    if ui
                        .add_enabled(
                            !listings_busy,
                            egui::Button::new(strings.pick(
                                "Reprice undercut",
                                "Fiyat kırılanları yenile",
                                "Переоценить",
                            )),
                        )
                        .clicked()
                    {
                        match crate::reprice_listings(selected_id) {
                            Ok(()) => push_log(
                                &self.log,
                                strings.pick(
                                    "Repricing undercut listings...",
                                    "Fiyat kırılan ilanlar yenileniyor...",
                                    "Переоценка лотов...",
                                ),
                            ),
                            Err(error) => push_log(&self.log, error),
                        }
                    }
                });
                if let Some(message) = &market_message {
                    ui.label(RichText::new(message).size(10.0).color(muted(ui)));
                }
                if listings.is_empty() {
                    ui.label(
                        RichText::new(strings.pick(
                            "No listings loaded. Market actions need a QR login session.",
                            "İlan yüklenmedi. Market işlemleri QR oturumu gerektirir.",
                            "Лоты не загружены. Нужна сессия QR.",
                        ))
                        .size(10.0)
                        .color(muted(ui)),
                    );
                } else {
                    for listing in &listings {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&listing.name).size(11.0));
                            ui.label(
                                RichText::new(currency.format_usd(listing.price))
                                    .size(10.5)
                                    .color(theme::success(ui)),
                            );
                            if let Some(lowest) = listing.lowest {
                                ui.label(
                                    RichText::new(format!(
                                        "{} {}",
                                        strings.pick("low", "en düşük", "мин"),
                                        currency.format_usd(lowest)
                                    ))
                                    .size(9.5)
                                    .color(muted(ui)),
                                );
                            }
                            if self.listing_cancel_confirm.as_deref()
                                == Some(listing.listing_id.as_str())
                            {
                                if ui
                                    .small_button(strings.pick("Confirm", "Onayla", "Подтвердить"))
                                    .clicked()
                                {
                                    cancel_listing = Some(listing.listing_id.clone());
                                }
                                if ui
                                    .small_button(strings.pick("No", "Hayır", "Нет"))
                                    .clicked()
                                {
                                    self.listing_cancel_confirm = None;
                                }
                            } else if ui
                                .small_button(strings.pick("Cancel", "İptal", "Отмена"))
                                .clicked()
                            {
                                self.listing_cancel_confirm = Some(listing.listing_id.clone());
                            }
                        });
                    }
                }
            },
        );

        ui.add_space(8.0);
        section(
            ui,
            "market_sell",
            Icon::Coin,
            strings.pick(
                "Sell duplicate cards",
                "Kopya kartları sat",
                "Продать копии карт",
            ),
            false,
            |ui| {
                ui.label(
                    RichText::new(strings.pick(
                        "Sells marketable duplicate cards and keeps the configured minimum copies per account.",
                        "Satılabilir kopya kartları satar ve hesapta yapılandırılmış minimum kopyayı bırakır.",
                        "Продаёт продаваемые копии карт, оставляя минимум копий.",
                    ))
                    .size(10.0)
                    .color(muted(ui)),
                );
                if self.sell_confirm {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(strings.pick(
                                "Sell duplicate cards now?",
                                "Kopya kartlar şimdi satılsın mı?",
                                "Продать копии сейчас?",
                            ))
                            .size(10.5)
                            .color(theme::warning(ui)),
                        );
                        if ui
                            .button(strings.pick("Confirm", "Onayla", "Подтвердить"))
                            .clicked()
                        {
                            self.sell_confirm = false;
                            sell_duplicates = true;
                        }
                        if ui
                            .button(strings.pick("Cancel", "İptal", "Отмена"))
                            .clicked()
                        {
                            self.sell_confirm = false;
                        }
                    });
                } else if ui
                    .button(strings.pick("Sell duplicates", "Kopyaları sat", "Продать копии"))
                    .clicked()
                {
                    self.sell_confirm = true;
                }
            },
        );

        if let Some(market_hash_name) = self.inventory_history.clone() {
            let stats = crate::price_history(&market_hash_name);
            section(
                ui,
                "price_history",
                Icon::Chart,
                strings.pick("Price history", "Fiyat geçmişi", "История цен"),
                true,
                |ui| {
                    ui.label(
                        RichText::new(&market_hash_name)
                            .size(10.5)
                            .strong()
                            .color(accent(ui)),
                    );
                    match stats {
                        Some((prices, min)) if !prices.is_empty() => {
                            let recent: Vec<String> = prices
                                .iter()
                                .rev()
                                .take(12)
                                .map(|price| format!("{price:.2}"))
                                .collect();
                            ui.label(RichText::new(recent.join("  ")).size(10.0).color(muted(ui)));
                            if let Some(min) = min {
                                ui.label(
                                    RichText::new(format!(
                                        "{} {}",
                                        strings.pick("Lowest:", "En düşük:", "Минимум:"),
                                        currency.format_usd(min)
                                    ))
                                    .size(10.0)
                                    .color(theme::success(ui)),
                                );
                            }
                        }
                        _ => {
                            ui.label(
                                RichText::new(strings.pick(
                                    "No price history yet. Enable it in Settings and refresh prices.",
                                    "Henüz fiyat geçmişi yok. Ayarlardan açıp fiyatları yenileyin.",
                                    "Истории цен пока нет.",
                                ))
                                .size(10.0)
                                .color(muted(ui)),
                            );
                        }
                    }
                    if ui
                        .small_button(strings.pick("Close", "Kapat", "Закрыть"))
                        .clicked()
                    {
                        self.inventory_history = None;
                    }
                },
            );
        }

        if load_listings {
            crate::load_market_listings(selected_id);
        }
        if let Some(listing_id) = cancel_listing {
            crate::cancel_market_listing(selected_id, listing_id);
            self.listing_cancel_confirm = None;
        }
        if sell_duplicates {
            match crate::sell_duplicate_cards(selected_id) {
                Ok(count) => push_log(
                    &self.log,
                    format!(
                        "{} {count}",
                        strings.pick(
                            "Selling duplicate cards:",
                            "Kopya kartlar satılıyor:",
                            "Продажа копий:"
                        )
                    ),
                ),
                Err(error) => push_log(&self.log, error),
            }
        }
    }

    fn trade_tab(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let accounts = crate::account_views();
        let accent = accent(ui);

        if let Some((ok, value)) = crate::take_trade_url_result() {
            if ok {
                self.trade_url_text = value.clone();
                self.settings.auto_send_main_trade_url = value;
                self.mark_dirty();
                push_log(
                    &self.log,
                    strings.pick(
                        "Trade URL fetched.",
                        "Takas bağlantısı alındı.",
                        "Ссылка обмена получена.",
                    ),
                );
            } else {
                push_log(
                    &self.log,
                    format!(
                        "{}{value}",
                        strings.pick(
                            "Trade URL error: ",
                            "Takas bağlantısı hatası: ",
                            "Ошибка ссылки обмена: "
                        )
                    ),
                );
            }
        }

        ui.label(RichText::new(strings.tab_trade_balance).size(20.0).strong());
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (subtab, label) in [
                (
                    TradeSubTab::Consolidate,
                    strings.pick("Consolidate", "Topla", "Собрать"),
                ),
                (
                    TradeSubTab::Balance,
                    strings.pick("Balance", "Bakiye", "Баланс"),
                ),
            ] {
                if ui
                    .selectable_label(self.trade_subtab == subtab, label)
                    .clicked()
                {
                    self.trade_subtab = subtab;
                }
            }
            let _ = accent;
        });
        ui.add_space(6.0);

        match self.trade_subtab {
            TradeSubTab::Consolidate => self.trade_consolidate(ui, strings, &accounts),
            TradeSubTab::Balance => self.trade_balance_view(ui, strings, &accounts),
        }
    }

    fn trade_consolidate(
        &mut self,
        ui: &mut egui::Ui,
        strings: &Strings,
        accounts: &[crate::AccountRow],
    ) {
        let mut changed = false;
        let accent = accent(ui);

        if accounts.is_empty() {
            ui.label(
                RichText::new(strings.no_accounts)
                    .size(11.0)
                    .color(muted(ui)),
            );
            return;
        }

        if self.trade_target.is_none()
            || !accounts
                .iter()
                .any(|account| Some(account.id) == self.trade_target)
        {
            self.trade_target = accounts.first().map(|account| account.id);
        }
        let target_id = self.trade_target.unwrap_or(accounts[0].id);
        let target = accounts.iter().find(|account| account.id == target_id);

        section(
            ui,
            "trade_target",
            Icon::User,
            strings.pick("Main target account", "Ana hedef hesap", "Основной аккаунт"),
            true,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    for account in accounts {
                        if ui
                            .selectable_label(
                                self.trade_target == Some(account.id),
                                &account.username,
                            )
                            .clicked()
                        {
                            self.trade_target = Some(account.id);
                            self.settings.auto_send_main_steam_id = account.steam_id;
                            self.main_steam_id_text = if account.steam_id > 0 {
                                account.steam_id.to_string()
                            } else {
                                String::new()
                            };
                            changed = true;
                        }
                    }
                });

                ui.add_space(4.0);
                ui.label(
                    RichText::new(strings.pick(
                        "Main trade URL (optional):",
                        "Ana takas bağlantısı (isteğe bağlı):",
                        "Ссылка обмена (необязательно):",
                    ))
                    .size(10.5)
                    .color(muted(ui)),
                );
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.trade_url_text)
                                .hint_text("https://steamcommunity.com/tradeoffer/new/?partner=...")
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        self.settings.auto_send_main_trade_url = self.trade_url_text.clone();
                        changed = true;
                    }
                    if ui
                        .small_button(strings.pick("Auto fetch", "Otomatik çek", "Получить"))
                        .clicked()
                    {
                        crate::request_trade_url(target_id);
                    }
                });
                if let Some(target) = target {
                    ui.label(
                        RichText::new(format!(
                            "SteamID: {} · {}",
                            target.steam_id,
                            strings.pick("QR session", "QR oturumu", "QR сессия")
                        ))
                        .size(9.5)
                        .color(muted(ui)),
                    );
                }
            },
        );

        section(
            ui,
            "trade_options",
            Icon::Shield,
            strings.pick("Sending rules", "Gönderim kuralları", "Правила отправки"),
            false,
            |ui| {
                if ui
                    .checkbox(
                        &mut self.trade_cards_only,
                        strings.pick("Cards only", "Sadece kartlar", "Только карты"),
                    )
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .checkbox(
                        &mut self.settings.auto_send_drops_to_main,
                        strings.pick(
                            "Auto-send drops only",
                            "Sadece drop'ları otomatik gönder",
                            "Автоотправка только дропов",
                        ),
                    )
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .checkbox(
                        &mut self.settings.auto_send_all_items_to_main,
                        strings.pick(
                            "Auto-send all items",
                            "Tüm eşyaları otomatik gönder",
                            "Автоотправка всех предметов",
                        ),
                    )
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .checkbox(
                        &mut self.settings.whitelist_enabled,
                        strings.pick(
                            "Whitelist mode (only listed items are traded)",
                            "Beyaz liste modu (sadece listedekiler takas edilir)",
                            "Режим белого списка",
                        ),
                    )
                    .changed()
                {
                    changed = true;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(strings.pick(
                            "Keep copies:",
                            "Tutulacak kopya:",
                            "Оставить копий:",
                        ))
                        .size(10.5),
                    );
                    ui.spacing_mut().slider_width = (ui.available_width() - 90.0).max(80.0);
                    if ui
                        .add(egui::Slider::new(
                            &mut self.settings.trade_keep_min_copies,
                            1..=10,
                        ))
                        .changed()
                    {
                        changed = true;
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(strings.pick(
                            "Chunk size:",
                            "Parça boyutu:",
                            "Размер партии:",
                        ))
                        .size(10.5),
                    );
                    ui.spacing_mut().slider_width = (ui.available_width() - 90.0).max(80.0);
                    if ui
                        .add(egui::Slider::new(
                            &mut self.settings.trade_chunk_size,
                            1..=255,
                        ))
                        .changed()
                    {
                        changed = true;
                    }
                });
                ui.label(
                    RichText::new(format!(
                        "{} {} · {} {} · {} {}",
                        self.settings.locked_market_hash_names.len(),
                        strings.pick("locked names", "kilitli isim", "забл. имён"),
                        self.settings.locked_asset_ids.len(),
                        strings.pick("locked assets", "kilitli eşya", "забл. предметов"),
                        self.settings.whitelist_market_hash_names.len(),
                        strings.pick("whitelisted", "beyaz listede", "в белом списке"),
                    ))
                    .size(9.5)
                    .color(muted(ui)),
                );
                ui.label(
                    RichText::new(strings.pick(
                        "Lock/whitelist lists are edited from item context menus.",
                        "Kilit/beyaz liste, eşya sağ tık menüsünden düzenlenir.",
                        "Списки задаются в контекстном меню предметов.",
                    ))
                    .size(9.5)
                    .color(muted(ui)),
                );
            },
        );

        ui.add_space(6.0);
        section(
            ui,
            "trade_sources",
            Icon::Trade,
            strings.pick("Source accounts", "Kaynak hesaplar", "Исходные аккаунты"),
            true,
            |ui| {
                let mut selectable: Vec<(u64, String, usize)> = Vec::new();
                for account in accounts {
                    if account.id == target_id || account.steam_id == 0 {
                        continue;
                    }
                    let eligible = crate::inventory_items(account.steam_id)
                        .iter()
                        .filter(|item| {
                            item.tradable
                                && (!self.trade_cards_only || item.app_id == 753)
                                && is_item_allowed_for_trade(item, &self.settings)
                        })
                        .count();
                    selectable.push((account.id, account.username.clone(), eligible));
                }
                if selectable.is_empty() {
                    ui.label(
                        RichText::new(strings.pick(
                            "No other accounts to consolidate from.",
                            "Toplanacak başka hesap yok.",
                            "Нет других аккаунтов.",
                        ))
                        .size(10.5)
                        .color(muted(ui)),
                    );
                } else {
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .small_button(strings.pick("Select all", "Tümünü seç", "Выбрать все"))
                            .clicked()
                        {
                            for (id, _, eligible) in &selectable {
                                if *eligible > 0 {
                                    self.trade_sources.insert(*id);
                                }
                            }
                        }
                        if ui
                            .small_button(strings.pick("Clear", "Temizle", "Очистить"))
                            .clicked()
                        {
                            self.trade_sources.clear();
                        }
                    });
                    for (id, username, eligible) in &selectable {
                        let mut selected = self.trade_sources.contains(id);
                        if ui
                            .checkbox(
                                &mut selected,
                                format!(
                                    "{username} — {eligible} {}",
                                    strings.pick("items", "eşya", "предм.")
                                ),
                            )
                            .changed()
                        {
                            if selected {
                                self.trade_sources.insert(*id);
                            } else {
                                self.trade_sources.remove(id);
                            }
                        }
                    }
                }
            },
        );

        let busy = crate::trade_results().1;
        ui.horizontal_wrapped(|ui| {
            let label = if busy {
                strings.pick("Sending...", "Gönderiliyor...", "Отправка...")
            } else {
                strings.pick(
                    "Create trade offer(s)",
                    "Takas teklifi oluştur",
                    "Создать обмен",
                )
            };
            if ui
                .add_enabled(
                    !busy && !self.trade_sources.is_empty(),
                    egui::Button::new(label),
                )
                .clicked()
            {
                let sources: Vec<u64> = self.trade_sources.iter().copied().collect();
                match crate::run_consolidate(target_id, sources, self.trade_cards_only) {
                    Ok(()) => push_log(
                        &self.log,
                        strings.pick(
                            "Trade batch started.",
                            "Takas partisi başlatıldı.",
                            "Пакет обменов запущен.",
                        ),
                    ),
                    Err(error) => push_log(&self.log, error),
                }
            }
            if busy {
                ui.spinner();
            }
        });
        let message = crate::action_message();
        if !message.is_empty() {
            ui.label(RichText::new(message).size(10.0).color(accent));
        }
        ui.label(
            RichText::new(strings.mobile_2fa_notice)
                .size(10.0)
                .color(theme::warning(ui)),
        );

        let (results, _) = crate::trade_results();
        if !results.is_empty() {
            ui.add_space(6.0);
            section(
                ui,
                "trade_results",
                Icon::Send,
                strings.pick("Offer status", "Teklif durumu", "Статус обменов"),
                true,
                |ui| {
                    for result in results.iter().rev().take(20) {
                        let color = if result.status == "Error" {
                            theme::danger(ui)
                        } else if result.status == "Pending" {
                            theme::warning(ui)
                        } else {
                            theme::success(ui)
                        };
                        ui.horizontal_wrapped(|ui| {
                            pill(ui, &result.status, color);
                            ui.label(
                                RichText::new(format!(
                                    "{} → {} · {}",
                                    result.source, result.target, result.item_count
                                ))
                                .size(10.0),
                            );
                        });
                        if !result.message.trim().is_empty() {
                            ui.label(RichText::new(&result.message).size(9.5).color(muted(ui)));
                        }
                    }
                },
            );
        }

        ui.add_space(6.0);
        section(
            ui,
            "trade_gifts",
            Icon::Gift,
            strings.pick(
                "Gifts & friends",
                "Hediyeler & arkadaşlar",
                "Подарки и друзья",
            ),
            false,
            |ui| {
                if ui
                    .checkbox(
                        &mut self.settings.auto_accept_incoming_gifts,
                        strings.pick(
                            "Auto-accept incoming gifts",
                            "Gelen hediyeleri otomatik kabul et",
                            "Авто-принятие подарков",
                        ),
                    )
                    .changed()
                {
                    changed = true;
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(strings.pick(
                            "Accept gifts now",
                            "Hediyeleri şimdi kabul et",
                            "Принять подарки",
                        ))
                        .clicked()
                    {
                        match crate::accept_gifts(target_id) {
                            Ok(()) => push_log(
                                &self.log,
                                strings.pick(
                                    "Accepting gifts...",
                                    "Hediyeler kabul ediliyor...",
                                    "Принятие подарков...",
                                ),
                            ),
                            Err(error) => push_log(&self.log, error),
                        }
                    }
                    if ui
                        .button(strings.pick(
                            "Add alts as friends",
                            "Altları arkadaş ekle",
                            "Добавить альтов в друзья",
                        ))
                        .clicked()
                    {
                        match crate::friend_alts(target_id) {
                            Ok(()) => push_log(
                                &self.log,
                                strings.pick(
                                    "Sending friend requests...",
                                    "Arkadaşlık istekleri gönderiliyor...",
                                    "Отправка запросов...",
                                ),
                            ),
                            Err(error) => push_log(&self.log, error),
                        }
                    }
                });
            },
        );

        // Badge set & gem advisor + duplicate catcher.
        let inventories: Vec<Vec<InventoryItem>> = accounts
            .iter()
            .map(|account| crate::inventory_items(account.steam_id))
            .collect();
        let slices: Vec<&[InventoryItem]> =
            inventories.iter().map(|items| items.as_slice()).collect();
        let duplicates = collect_duplicates_across_accounts(
            &slices,
            &self.settings,
            self.settings.trade_keep_min_copies,
        );
        let badges = summarize_badge_sets_and_gems(&slices, 0.03);
        if duplicates.excess_copy_count > 0 || !badges.is_empty() {
            section(
                ui,
                "trade_advisor",
                Icon::Chart,
                strings.pick(
                    "Badge set & gem advisor",
                    "Rozet seti & cevher danışmanı",
                    "Советник по наборам",
                ),
                false,
                |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} {} · {} {} · {} {}",
                            duplicates.distinct_duplicate_names,
                            strings.pick("duplicate names", "kopya isim", "дублей"),
                            duplicates.excess_copy_count,
                            strings.pick("excess copies", "fazla kopya", "лишних копий"),
                            duplicates.excluded_locked_count,
                            strings.pick("locked excluded", "kilitli hariç", "заблокировано"),
                        ))
                        .size(10.0)
                        .color(theme::warning(ui)),
                    );
                    for badge in badges.iter().take(20) {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&badge.game_name).size(10.5).strong());
                            ui.label(
                                RichText::new(format!(
                                    "{}/{} · {} dup · {} gem",
                                    badge.unique_cards,
                                    badge.total_cards,
                                    badge.duplicate_cards,
                                    badge.gem_candidates
                                ))
                                .size(9.5)
                                .color(muted(ui)),
                            );
                        });
                    }
                },
            );
        }

        let history = crate::trade_history();
        if !history.is_empty() {
            section(
                ui,
                "trade_history",
                Icon::Clock,
                strings.pick("Trade history", "Takas geçmişi", "История обменов"),
                false,
                |ui| {
                    if ui
                        .small_button(strings.pick("Clear history", "Geçmişi temizle", "Очистить"))
                        .clicked()
                    {
                        crate::clear_trade_history();
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("trade_history_list")
                        .max_height(180.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for entry in history.iter().rev().take(25) {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(&entry.timestamp).size(9.0).color(muted(ui)),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "{} → {} · {}",
                                            entry.source_username,
                                            entry.target_username,
                                            entry.item_count
                                        ))
                                        .size(9.5),
                                    );
                                    ui.label(RichText::new(&entry.status).size(9.0).color(
                                        if entry.status == "Error" {
                                            theme::danger(ui)
                                        } else {
                                            theme::success(ui)
                                        },
                                    ));
                                });
                            }
                        });
                },
            );
        }

        if changed {
            self.mark_dirty();
        }
    }

    fn trade_balance_view(
        &mut self,
        ui: &mut egui::Ui,
        strings: &Strings,
        accounts: &[crate::AccountRow],
    ) {
        let currency = self.settings.display_currency;
        let mut total_value = 0.0f64;
        let mut total_cards = 0usize;
        let mut total_sold = 0u64;
        let mut total_gross = 0.0f64;
        let mut total_net = 0.0f64;
        let mut total_hours = 0.0f64;

        let mut rows: Vec<(u64, String, u64, f64, usize, u64, f64, f64, f64)> = Vec::new();
        for account in accounts {
            let items = crate::inventory_items(account.steam_id);
            let mut value = 0.0f64;
            let mut cards = 0usize;
            for item in &items {
                if let Some(price) = item.market_price {
                    value += price * f64::from(item.amount.max(1));
                }
                if item.app_id == 753 {
                    cards += item.amount.max(1) as usize;
                }
            }
            total_value += value;
            total_cards += cards;
            total_sold += account.total_items_sold;
            total_gross += account.total_gross_earned;
            total_net += account.total_net_earned;
            total_hours += account.hours_boosted;
            rows.push((
                account.id,
                account.username.clone(),
                account.steam_id,
                value,
                cards,
                account.total_items_sold,
                account.total_gross_earned,
                account.total_net_earned,
                account.hours_boosted,
            ));
        }

        let card_width = ((ui.available_width() - 8.0) / 2.0).max(120.0);
        egui::Grid::new("balance_stat_grid")
            .num_columns(2)
            .spacing([8.0, 8.0])
            .show(ui, |ui| {
                stat_card(
                    ui,
                    card_width,
                    Icon::Coin,
                    &currency.format_usd(total_value),
                    strings.pick("Inventory value", "Envanter değeri", "Стоимость"),
                    theme::success(ui),
                );
                stat_card(
                    ui,
                    card_width,
                    Icon::Card,
                    &total_cards.to_string(),
                    strings.pick("Cards earned", "Kazanılan kart", "Карты"),
                    accent(ui),
                );
                ui.end_row();
                stat_card(
                    ui,
                    card_width,
                    Icon::Chart,
                    &format!("${total_net:.2}"),
                    strings.pick("Net sold", "Net satış", "Чистая продажа"),
                    theme::warning(ui),
                );
                stat_card(
                    ui,
                    card_width,
                    Icon::Clock,
                    &short_hours(total_hours),
                    strings.pick("Total hours", "Toplam saat", "Часы"),
                    accent(ui),
                );
                ui.end_row();
            });

        ui.label(
            RichText::new(format!(
                "{}: {total_sold} · {}: ${total_gross:.2}",
                strings.pick("Items sold", "Satılan eşya", "Продано"),
                strings.pick("Gross", "Brüt", "Валовой")
            ))
            .size(10.0)
            .color(muted(ui)),
        );

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(strings.pick(
                    "Refresh all values",
                    "Tüm değerleri yenile",
                    "Обновить значения",
                ))
                .clicked()
            {
                crate::refresh_inventory();
            }
            if ui
                .button(strings.pick(
                    "Reset statistics",
                    "İstatistikleri sıfırla",
                    "Сбросить статистику",
                ))
                .clicked()
            {
                crate::reset_account_stats();
            }
            if ui
                .button(strings.pick("CSV export", "CSV dışa aktar", "Экспорт CSV"))
                .clicked()
            {
                self.run_action(Action::ExportAccountsCsv, ui.ctx());
            }
        });

        ui.add_space(6.0);
        section(
            ui,
            "balance_accounts",
            Icon::Users,
            strings.pick("Account balances", "Hesap bilançoları", "Балансы аккаунтов"),
            true,
            |ui| {
                if rows.is_empty() {
                    ui.label(
                        RichText::new(strings.no_accounts)
                            .size(11.0)
                            .color(muted(ui)),
                    );
                }
                for (id, username, steam_id, value, cards, sold, gross, net, hours) in &rows {
                    egui::Frame::none()
                        .fill(theme::card_fill(ui.ctx()))
                        .stroke(Stroke::new(
                            1.0_f32,
                            ui.visuals().widgets.noninteractive.bg_stroke.color,
                        ))
                        .rounding(10.0)
                        .inner_margin(egui::Margin::same(9.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            if ui
                                .selectable_label(false, RichText::new(username).strong())
                                .clicked()
                            {
                                self.open_account(*id);
                            }
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} {}",
                                        currency.format_usd(*value),
                                        strings.pick("value", "değer", "стоимость")
                                    ))
                                    .size(10.0)
                                    .color(theme::success(ui)),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "{cards} {}",
                                        strings.pick("cards", "kart", "карт")
                                    ))
                                    .size(10.0)
                                    .color(accent(ui)),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "{} / {}",
                                        sold,
                                        strings.pick("sold", "satılan", "продано")
                                    ))
                                    .size(10.0)
                                    .color(muted(ui)),
                                );
                                ui.label(
                                    RichText::new(format!("${net:.2} net · ${gross:.2} gross"))
                                        .size(10.0)
                                        .color(theme::warning(ui)),
                                );
                                ui.label(
                                    RichText::new(format!("{hours:.1}h"))
                                        .size(10.0)
                                        .color(muted(ui)),
                                );
                            });
                            ui.label(
                                RichText::new(format!("SteamID {steam_id}"))
                                    .size(9.0)
                                    .color(muted(ui)),
                            );
                        });
                    ui.add_space(5.0);
                }
            },
        );
    }

    fn trade_tab_legacy(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let mut changed = false;
        let accounts = crate::account_views();
        let currency = self.settings.display_currency;

        ui.label(RichText::new(strings.tab_trade_balance).size(20.0).strong());
        ui.add_space(4.0);

        let mut total_value = 0.0f64;
        let mut copies = 0usize;
        let mut tradable = 0usize;
        for account in &accounts {
            for item in crate::inventory_items(account.steam_id) {
                if let Some(price) = item.market_price {
                    total_value += price * f64::from(item.amount.max(1));
                }
                if item.amount > 1 {
                    copies += (item.amount - 1) as usize;
                }
                if item.tradable {
                    tradable += 1;
                }
            }
        }

        section(
            ui,
            "trade_balance",
            Icon::Coin,
            strings.pick("Trade balance", "Takas bakiyesi", "Баланс обмена"),
            true,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    let value_text = currency.format_usd(total_value);
                    ui.add(Chip {
                        icon: Icon::Coin,
                        text: &value_text,
                        color: theme::success(ui),
                    });
                    let copies_text =
                        format!("{} {}", copies, strings.pick("copies", "kopya", "копий"));
                    ui.add(Chip {
                        icon: Icon::Box,
                        text: &copies_text,
                        color: theme::warning(ui),
                    });
                    let tradable_text = format!(
                        "{} {}",
                        tradable,
                        strings.pick("tradable", "takas", "обмен")
                    );
                    ui.add(Chip {
                        icon: Icon::Trade,
                        text: &tradable_text,
                        color: accent(ui),
                    });
                });
                if accounts.is_empty() {
                    ui.label(
                        RichText::new(strings.no_accounts)
                            .size(11.0)
                            .color(muted(ui)),
                    );
                }
            },
        );

        ui.add_space(8.0);
        section(
            ui,
            "trade_send",
            Icon::Send,
            strings.pick("Automatic sending", "Otomatik gönderim", "Автоотправка"),
            false,
            |ui| {
                let response = ui.checkbox(
                    &mut self.settings.auto_send_all_items_to_main,
                    strings.pick(
                        "Auto-send all items to main",
                        "Tüm eşyaları ana hesaba gönder",
                        "Автоотправка всех предметов",
                    ),
                );
                if response.changed() {
                    changed = true;
                }

                ui.add_space(4.0);
                ui.label(
                    RichText::new(strings.pick(
                        "Main Steam ID (64-bit):",
                        "Ana Steam ID (64-bit):",
                        "Основной Steam ID (64-bit):",
                    ))
                    .size(10.5)
                    .color(muted(ui)),
                );
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.main_steam_id_text)
                            .hint_text("76561198...")
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    self.settings.auto_send_main_steam_id =
                        self.main_steam_id_text.trim().parse::<u64>().unwrap_or(0);
                    changed = true;
                }
                ui.label(
                    RichText::new(strings.pick(
                        "Main trade URL:",
                        "Ana takas bağlantısı:",
                        "Ссылка обмена:",
                    ))
                    .size(10.5)
                    .color(muted(ui)),
                );
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.settings.auto_send_main_trade_url)
                            .hint_text("https://steamcommunity.com/tradeoffer/new/?partner=...")
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    changed = true;
                }

                ui.add_space(4.0);
                ui.label(
                    RichText::new(strings.mobile_2fa_notice)
                        .size(10.5)
                        .color(theme::warning(ui)),
                );
                ui.label(
                    RichText::new(strings.pick(
                        "Auto-send needs a Steam web session (QR login) and mobile confirmation. It stays disabled in the imported Android config until then.",
                        "Otomatik gönderim Steam web oturumu (QR girişi) ve mobil onay gerektirir. Bunlar eklenene kadar Android yapılandırmasında kapalı kalır.",
                        "Для автоотправки нужна веб-сессия Steam и мобильное подтверждение.",
                    ))
                    .size(10.5)
                    .color(muted(ui)),
                );
            },
        );

        ui.add_space(8.0);
        section(
            ui,
            "trade_gifts",
            Icon::Gift,
            strings.pick("Gifts", "Hediyeler", "Подарки"),
            false,
            |ui| {
                let response = ui.checkbox(
                    &mut self.settings.auto_accept_incoming_gifts,
                    strings.pick(
                        "Auto-accept incoming gifts",
                        "Gelen hediyeleri otomatik kabul et",
                        "Авто-принятие подарков",
                    ),
                );
                if response.changed() {
                    changed = true;
                }
            },
        );

        ui.add_space(8.0);
        section(
            ui,
            "trade_rules",
            Icon::Shield,
            strings.pick(
                "Duplicate catcher & rules",
                "Kopya yakalayıcı & kurallar",
                "Ловец копий и правила",
            ),
            false,
            |ui| {
                ui.label(
                    RichText::new(strings.pick(
                        "Keep at least this many copies on each account:",
                        "Her hesapta en az bu kadar kopya bırak:",
                        "Оставлять минимум копий на аккаунте:",
                    ))
                    .size(10.5),
                );
                ui.spacing_mut().slider_width = (ui.available_width() - 70.0).max(90.0);
                let response = ui.add(egui::Slider::new(
                    &mut self.settings.trade_keep_min_copies,
                    1..=10,
                ));
                if response.changed() {
                    changed = true;
                }

                let response = ui.checkbox(
                    &mut self.settings.whitelist_enabled,
                    strings.pick(
                        "Whitelist mode (only listed items are traded)",
                        "Beyaz liste modu (sadece listedekiler takas edilir)",
                        "Режим белого списка",
                    ),
                );
                if response.changed() {
                    changed = true;
                }

                let response = ui.checkbox(
                    &mut self.settings.inventory_tracking,
                    strings.opt_inventory_tracking,
                );
                if response.changed() {
                    changed = true;
                }

                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "{} {} · {} {} · {} {}",
                        self.settings.locked_market_hash_names.len(),
                        strings.pick("locked names", "kilitli isim", "забл. имён"),
                        self.settings.locked_asset_ids.len(),
                        strings.pick("locked assets", "kilitli eşya", "забл. предметов"),
                        self.settings.whitelist_market_hash_names.len(),
                        strings.pick("whitelisted", "beyaz listede", "в белом списке"),
                    ))
                    .size(10.0)
                    .color(muted(ui)),
                );
                ui.label(
                    RichText::new(strings.pick(
                        "Lock and whitelist lists are managed from the desktop app or the imported config.",
                        "Kilit ve beyaz liste, masaüstü uygulamasından veya içe aktarılan yapılandırmadan yönetilir.",
                        "Списки блокировок и белый список задаются в десктопном приложении или импортом конфига.",
                    ))
                    .size(10.0)
                    .color(muted(ui)),
                );
            },
        );

        let history: Vec<String> = crate::log_lines(200)
            .into_iter()
            .map(|(_, line)| line)
            .filter(|line| {
                let lower = line.to_lowercase();
                lower.contains("trade")
                    || lower.contains("takas")
                    || lower.contains("sell")
                    || lower.contains("satış")
                    || lower.contains("listing")
            })
            .collect();
        if !history.is_empty() {
            ui.add_space(8.0);
            section(
                ui,
                "trade_history",
                Icon::Clock,
                strings.pick(
                    "Recent trade activity",
                    "Son takas etkinliği",
                    "История обменов",
                ),
                false,
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("trade_history_log")
                        .max_height(150.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for line in history.iter().rev().take(20) {
                                ui.label(RichText::new(line).size(9.5).color(muted(ui)));
                            }
                        });
                },
            );
        }

        if changed {
            self.mark_dirty();
        }
    }

    fn accounts_tab(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        if let Some(id) = self.selected_account {
            self.account_detail_tab(ui, strings, id);
            return;
        }

        let accounts = crate::account_views();
        let accent = accent(ui);

        ui.label(
            RichText::new(strings.pick("Accounts", "Hesaplar", "Аккаунты"))
                .size(20.0)
                .strong(),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if icons::button(
                ui,
                Icon::Play,
                strings.pick("Start all", "Tümünü başlat", "Запустить все"),
                theme::success(ui),
            ) {
                self.run_action(Action::StartAll, ui.ctx());
            }
            if icons::button(
                ui,
                Icon::Stop,
                strings.pick("Stop all", "Tümünü durdur", "Остановить все"),
                theme::danger(ui),
            ) {
                self.run_action(Action::StopAll, ui.ctx());
            }
            if icons::button(
                ui,
                Icon::Restart,
                strings.pick("Restart all", "Tümünü yenile", "Перезапустить все"),
                accent,
            ) {
                let ids: Vec<u64> = accounts.iter().map(|account| account.id).collect();
                for id in ids {
                    let _ = crate::restart_account(id);
                }
            }
        });

        let message = crate::action_message();
        if !message.is_empty() {
            ui.label(RichText::new(message).size(10.5).color(theme::warning(ui)));
        }

        ui.add_space(6.0);
        self.add_account_section(ui, strings);
        self.game_search_section(ui, strings);

        section(
            ui,
            "accounts_full",
            Icon::Users,
            &format!(
                "{} ({})",
                strings.pick("Account list", "Hesap listesi", "Список аккаунтов"),
                accounts.len()
            ),
            true,
            |ui| {
                if accounts.is_empty() {
                    ui.label(RichText::new(strings.no_accounts).strong());
                    ui.label(
                        RichText::new(strings.no_accounts_hint)
                            .size(11.0)
                            .color(muted(ui)),
                    );
                    return;
                }
                for account in &accounts {
                    if account_card(ui, account, strings) {
                        self.open_account(account.id);
                    }
                    ui.horizontal_wrapped(|ui| {
                        if account.has_2fa {
                            pill(
                                ui,
                                strings.pick("2FA ready", "2FA hazır", "2FA готов"),
                                theme::success(ui),
                            );
                        } else {
                            pill(ui, strings.pick("No 2FA", "2FA yok", "Нет 2FA"), muted(ui));
                        }
                        if account.has_identity_secret {
                            pill(
                                ui,
                                strings.pick("Market confirm", "Pazar onayı", "Подтверждение"),
                                accent,
                            );
                        }
                        if let Some(persona) = &account.persona_name {
                            if !persona.trim().is_empty() {
                                ui.label(RichText::new(persona).size(10.0).color(muted(ui)));
                            }
                        }
                        if account.total_cards_earned > 0 {
                            icons::label_inline(
                                ui,
                                Icon::Card,
                                &account.total_cards_earned.to_string(),
                                10.0,
                                muted(ui),
                            );
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if icons::button(
                            ui,
                            Icon::Play,
                            strings.pick("Start", "Başlat", "Старт"),
                            theme::success(ui),
                        ) {
                            let _ = crate::start_account(account.id);
                        }
                        if icons::button(
                            ui,
                            Icon::Stop,
                            strings.pick("Stop", "Durdur", "Стоп"),
                            theme::danger(ui),
                        ) {
                            let _ = crate::stop_account(account.id);
                        }
                        if icons::button(
                            ui,
                            Icon::Restart,
                            strings.pick("Restart", "Yenile", "Перезапуск"),
                            accent,
                        ) {
                            let _ = crate::restart_account(account.id);
                        }
                        if icons::button(
                            ui,
                            Icon::Shield,
                            strings.pick("Ban check", "Ban denetle", "Проверить бан"),
                            accent,
                        ) {
                            match crate::refresh_account_health(account.id) {
                                Ok(()) => push_log(
                                    &self.log,
                                    strings.pick(
                                        "Ban check started.",
                                        "Ban denetimi başlatıldı.",
                                        "Проверка бана запущена.",
                                    ),
                                ),
                                Err(error) => push_log(&self.log, error),
                            }
                        }
                        if self.delete_confirm_account == Some(account.id) {
                            if icons::button(
                                ui,
                                Icon::Check,
                                strings.pick("Confirm delete", "Silmeyi onayla", "Удалить"),
                                theme::danger(ui),
                            ) {
                                match crate::delete_account(account.id) {
                                    Ok(()) => {
                                        self.delete_confirm_account = None;
                                    }
                                    Err(error) => push_log(&self.log, error),
                                }
                            }
                            if ui
                                .small_button(strings.pick("Cancel", "İptal", "Отмена"))
                                .clicked()
                            {
                                self.delete_confirm_account = None;
                            }
                        } else if icons::button(
                            ui,
                            Icon::Trash,
                            strings.pick("Delete", "Sil", "Удалить"),
                            theme::danger(ui),
                        ) {
                            self.delete_confirm_account = Some(account.id);
                        }
                    });
                    ui.add_space(6.0);
                }
            },
        );
    }

    fn logs_tab(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let accent = accent(ui);
        ui.label(
            RichText::new(strings.pick("Live logs", "Canlı loglar", "Живые логи"))
                .size(20.0)
                .strong(),
        );
        ui.add_space(4.0);

        ui.horizontal_wrapped(|ui| {
            if icons::button(
                ui,
                Icon::Store,
                strings.pick("Import", "İçe aktar", "Импорт"),
                accent,
            ) {
                self.run_action(Action::Import, ui.ctx());
            }
            if ui
                .small_button(strings.pick("CSV export", "CSV dışa aktar", "Экспорт CSV"))
                .clicked()
            {
                let lines = crate::log_lines(2000)
                    .into_iter()
                    .map(|(level, line)| format!("{level};{line}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                if let Some(controller) = &self.controller {
                    match controller.export_text("supboost-logs.csv", &lines) {
                        Ok(()) => push_log(
                            &self.log,
                            strings.pick(
                                "Log export opened.",
                                "Log dışa aktarma açıldı.",
                                "Экспорт логов открыт.",
                            ),
                        ),
                        Err(error) => push_log(&self.log, error),
                    }
                }
            }
            if ui
                .small_button(strings.pick("TXT export", "TXT dışa aktar", "Экспорт TXT"))
                .clicked()
            {
                let lines = crate::log_lines(2000)
                    .into_iter()
                    .map(|(level, line)| format!("[{level}] {line}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                if let Some(controller) = &self.controller {
                    match controller.export_text("supboost-logs.txt", &lines) {
                        Ok(()) => push_log(
                            &self.log,
                            strings.pick(
                                "Log export opened.",
                                "Log dışa aktarma açıldı.",
                                "Экспорт логов открыт.",
                            ),
                        ),
                        Err(error) => push_log(&self.log, error),
                    }
                }
            }
            if ui
                .small_button(strings.pick("Copy", "Kopyala", "Копировать"))
                .clicked()
            {
                let lines = crate::log_lines(2000)
                    .into_iter()
                    .map(|(level, line)| format!("[{level}] {line}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                ui.ctx().copy_text(lines);
                push_log(
                    &self.log,
                    strings.pick("Logs copied.", "Loglar kopyalandı.", "Логи скопированы."),
                );
            }
            if icons::button(
                ui,
                Icon::Trash,
                strings.pick("Clear", "Temizle", "Очистить"),
                theme::danger(ui),
            ) {
                self.run_action(Action::ClearLog, ui.ctx());
            }
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (filter, label) in [
                (LogFilter::All, strings.pick("All", "Tümü", "Все")),
                (LogFilter::Info, "Info"),
                (
                    LogFilter::Success,
                    strings.pick("Success", "Başarılı", "Успех"),
                ),
                (
                    LogFilter::Warn,
                    strings.pick("Warning", "Uyarı", "Внимание"),
                ),
                (LogFilter::Error, strings.pick("Error", "Hata", "Ошибка")),
            ] {
                if ui
                    .selectable_label(self.log_filter == filter, label)
                    .clicked()
                {
                    self.log_filter = filter;
                }
            }
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.log_search)
                .hint_text(strings.pick("Search logs...", "Loglarda ara...", "Поиск в логах..."))
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.0);

        let query = self.log_search.trim().to_lowercase();
        let mut rows: Vec<(String, String)> = crate::log_lines(2000);
        for line in self.log.lock().unwrap().iter() {
            rows.push((guess_log_level(line).to_string(), line.clone()));
        }
        rows.retain(|(level, line)| {
            let matches_level = match self.log_filter {
                LogFilter::All => true,
                LogFilter::Info => level.eq_ignore_ascii_case("INFO"),
                LogFilter::Success => level.eq_ignore_ascii_case("SUCCESS"),
                LogFilter::Warn => level.eq_ignore_ascii_case("WARN"),
                LogFilter::Error => level.eq_ignore_ascii_case("ERROR"),
            };
            let matches_query = query.is_empty() || line.to_lowercase().contains(&query);
            matches_level && matches_query
        });

        ui.label(
            RichText::new(format!("{}", rows.len()))
                .size(9.5)
                .color(muted(ui)),
        );
        egui::ScrollArea::vertical()
            .id_salt("logs_tab_scroll")
            .max_height(ui.available_height().max(200.0))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (level, line) in rows.iter().rev() {
                    let color = log_level_color(ui, level);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(level).size(8.5).color(color).monospace());
                        ui.label(RichText::new(line).size(9.5).monospace());
                    });
                }
            });
    }

    fn bot_tab(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let mut changed = false;
        ui.label(
            RichText::new(strings.pick(
                "Bot & notifications",
                "Bot & bildirimler",
                "Бот и уведомления",
            ))
            .size(20.0)
            .strong(),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(strings.pick(
                "Telegram and Discord notifications, custom templates and a test button.",
                "Telegram ve Discord bildirimleri, özel şablonlar ve test butonu.",
                "Уведомления Telegram и Discord, шаблоны и тест.",
            ))
            .size(10.5)
            .color(muted(ui)),
        );
        ui.add_space(8.0);

        section(
            ui,
            "bot_telegram",
            Icon::Send,
            strings.pick("Telegram", "Telegram", "Telegram"),
            true,
            |ui| {
                if ui
                    .checkbox(
                        &mut self.settings.telegram_enabled,
                        strings.pick(
                            "Enable Telegram notifications",
                            "Telegram bildirimlerini etkinleştir",
                            "Включить уведомления Telegram",
                        ),
                    )
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.settings.telegram_bot_token)
                            .password(true)
                            .hint_text(strings.pick("Bot token", "Bot token", "Токен бота"))
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.settings.telegram_chat_id)
                            .hint_text(strings.pick("Chat ID", "Chat ID", "Chat ID"))
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    changed = true;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(strings.pick("Bot language:", "Bot dili:", "Язык бота:"))
                            .size(10.5),
                    );
                    for (language, label) in [
                        (Language::English, "EN"),
                        (Language::Turkish, "TR"),
                        (Language::Russian, "RU"),
                    ] {
                        if ui
                            .selectable_label(self.settings.telegram_language == language, label)
                            .clicked()
                        {
                            self.settings.telegram_language = language;
                            changed = true;
                        }
                    }
                });
                for (value, label) in [
                    (
                        &mut self.settings.telegram_notify_cards,
                        strings.pick("Card drops", "Kart düşmeleri", "Выпадение карт"),
                    ),
                    (
                        &mut self.settings.telegram_notify_afk,
                        strings.pick("AFK replies", "AFK yanıtları", "AFK-ответы"),
                    ),
                    (
                        &mut self.settings.telegram_notify_status,
                        strings.pick("Status changes", "Durum değişiklikleri", "Смена статуса"),
                    ),
                ] {
                    if ui.checkbox(value, label).changed() {
                        changed = true;
                    }
                }
                if ui
                    .button(strings.pick(
                        "Send test message",
                        "Test mesajı gönder",
                        "Отправить тест",
                    ))
                    .clicked()
                {
                    self.run_action(Action::TelegramTest, ui.ctx());
                }
                ui.label(
                    RichText::new(strings.pick(
                        "Commands: /start /stop /restart /list /add /remove /guard /help",
                        "Komutlar: /start /stop /restart /list /add /remove /guard /help",
                        "Команды: /start /stop /restart /list /add /remove /guard /help",
                    ))
                    .size(9.5)
                    .color(muted(ui)),
                );
            },
        );

        section(
            ui,
            "bot_discord",
            Icon::Send,
            strings.pick("Discord webhook", "Discord webhook", "Discord вебхук"),
            true,
            |ui| {
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.settings.discord_webhook_url)
                            .hint_text("https://discord.com/api/webhooks/...")
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    changed = true;
                }
                for (value, label) in [
                    (
                        &mut self.settings.discord_notify_cards,
                        strings.pick("Card drops", "Kart düşmeleri", "Выпадение карт"),
                    ),
                    (
                        &mut self.settings.discord_notify_errors,
                        strings.pick("Errors", "Hatalar", "Ошибки"),
                    ),
                    (
                        &mut self.settings.discord_notify_status,
                        strings.pick("Status changes", "Durum değişiklikleri", "Смена статуса"),
                    ),
                ] {
                    if ui.checkbox(value, label).changed() {
                        changed = true;
                    }
                }
            },
        );

        section(
            ui,
            "bot_templates",
            Icon::Wrench,
            strings.pick(
                "Notification templates",
                "Bildirim şablonları",
                "Шаблоны уведомлений",
            ),
            false,
            |ui| {
                ui.label(
                    RichText::new(strings.pick(
                        "Placeholders: {account} {game} {card} {price} {total_profit}",
                        "Yer tutucular: {account} {game} {card} {price} {total_profit}",
                        "Плейсхолдеры: {account} {game} {card} {price} {total_profit}",
                    ))
                    .size(10.0)
                    .color(muted(ui)),
                );
                ui.label(RichText::new("Telegram").size(11.0).strong());
                if ui
                    .add(
                        egui::TextEdit::multiline(&mut self.settings.telegram_card_template)
                            .desired_rows(4)
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    changed = true;
                }
                ui.label(RichText::new("Discord").size(11.0).strong());
                if ui
                    .add(
                        egui::TextEdit::multiline(&mut self.settings.discord_card_template)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .button(strings.pick(
                        "Reset to defaults",
                        "Varsayılana dön",
                        "Сбросить по умолчанию",
                    ))
                    .clicked()
                {
                    self.settings.telegram_card_template =
                        supbooster_core::data::default_telegram_card_template();
                    self.settings.discord_card_template =
                        supbooster_core::data::default_discord_card_template();
                    changed = true;
                }
            },
        );

        if changed {
            self.mark_dirty();
        }
    }

    fn settings_tab(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let mut changed = false;
        let mut preset: Option<Preset> = None;
        let mut action: Option<Action> = None;

        ui.label(RichText::new(strings.tab_settings).size(20.0).strong());
        ui.add_space(2.0);
        ui.label(
            RichText::new(strings.pick(
                "Compressed desktop settings. Tap a card header to collapse it.",
                "Masaüstü ayarlarının sıkıştırılmış hali. Kapatmak için kart başlığına dokunun.",
                "Сжатая версия настроек. Нажмите на заголовок, чтобы свернуть.",
            ))
            .size(10.5)
            .color(muted(ui)),
        );
        ui.add_space(8.0);

        section(
            ui,
            "appearance",
            Icon::Palette,
            strings.pick("Appearance & Theme", "Görünüm & Tema", "Оформление и тема"),
            true,
            |ui| {
                ui.label(
                    RichText::new(strings.pick("Theme mode:", "Tema modu:", "Тема:")).size(11.0),
                );
                ui.horizontal_wrapped(|ui| {
                    for (mode, label) in [
                        (ThemeMode::Dark, strings.pick("Dark", "Koyu", "Тёмная")),
                        (ThemeMode::Light, strings.pick("Light", "Açık", "Светлая")),
                        (
                            ThemeMode::System,
                            strings.pick("System", "Sistem", "Системная"),
                        ),
                    ] {
                        if ui
                            .selectable_label(self.settings.theme_mode == mode, label)
                            .clicked()
                        {
                            set_theme_mode(&mut self.settings, mode);
                            changed = true;
                        }
                    }
                });

                ui.add_space(6.0);
                ui.label(
                    RichText::new(strings.pick("Presets:", "Ön ayarlar:", "Пресеты:")).size(11.0),
                );
                ui.horizontal_wrapped(|ui| {
                    for (value, label) in [
                        (Preset::Nord, "Nord"),
                        (Preset::Dracula, "Dracula"),
                        (Preset::Solarized, "Solarized"),
                        (
                            Preset::Default,
                            strings.pick("Default", "Varsayılan", "По умолчанию"),
                        ),
                    ] {
                        if ui.button(label).clicked() {
                            preset = Some(value);
                        }
                    }
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(
                    RichText::new(strings.pick(
                        "Color customization",
                        "Renk özelleştirme",
                        "Настройка цветов",
                    ))
                    .size(12.5)
                    .strong(),
                );
                if color_row(
                    ui,
                    strings.label_surface_color,
                    &mut self.settings.custom_colors.surface,
                ) {
                    changed = true;
                }
                if color_row(
                    ui,
                    strings.label_text_color,
                    &mut self.settings.custom_colors.text,
                ) {
                    changed = true;
                }
                if color_row(
                    ui,
                    strings.label_accent_color,
                    &mut self.settings.custom_colors.accent,
                ) {
                    changed = true;
                }

                ui.add_space(4.0);
                if ui.button(strings.btn_reset_theme_colors).clicked() {
                    self.settings.custom_colors = if self.settings.theme_mode == ThemeMode::Light {
                        CustomThemeColors::light_default()
                    } else {
                        CustomThemeColors::dark_default()
                    };
                    changed = true;
                }
            },
        );

        section(
            ui,
            "language",
            Icon::Globe,
            strings.pick("Language Selection", "Dil Seçimi", "Выбор языка"),
            true,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (language, label) in [
                        (Language::English, "EN English"),
                        (Language::Turkish, "TR Türkçe"),
                        (Language::Russian, "RU Русский"),
                    ] {
                        if ui
                            .selectable_label(self.settings.language == language, label)
                            .clicked()
                        {
                            self.settings.language = language;
                            changed = true;
                        }
                    }
                });
            },
        );

        section(
            ui,
            "scale",
            Icon::Search,
            strings.pick(
                "UI Scaling & Zoom",
                "Arayüz Ölçeği & Yakınlaştırma",
                "Масштаб интерфейса",
            ),
            true,
            |ui| {
                ui.spacing_mut().slider_width = (ui.available_width() - 70.0).max(90.0);
                let response = ui.add(
                    egui::Slider::new(&mut self.settings.ui_scale, 0.8..=1.5)
                        .step_by(0.05)
                        .suffix("x"),
                );
                if response.changed() {
                    changed = true;
                }
                ui.add_space(4.0);
                if ui.button(strings.zoom_reset_btn).clicked() {
                    self.settings.ui_scale = 1.0;
                    changed = true;
                }
            },
        );

        section(
            ui,
            "window",
            Icon::Dashboard,
            strings.pick("Window & UI", "Pencere & Arayüz", "Окно и интерфейс"),
            true,
            |ui| {
                let response = ui.checkbox(
                    &mut self.settings.compact_mode,
                    strings.pick("Compact mode", "Kompakt mod", "Компактный режим"),
                );
                if response.changed() {
                    changed = true;
                }
                let response = ui.checkbox(
                    &mut self.settings.prevent_sleep,
                    strings.pick(
                        "Prevent sleep during boost",
                        "Uykuyu engelle (boost sırasında)",
                        "Запрет сна во время буста",
                    ),
                );
                if response.changed() {
                    changed = true;
                }
                let response = ui.checkbox(
                    &mut self.settings.card_drop_tracking,
                    strings.opt_card_drop_tracking,
                );
                if response.changed() {
                    changed = true;
                }
            },
        );

        section(
            ui,
            "system",
            Icon::Shield,
            strings.pick("System features", "Sistem özellikleri", "Системные функции"),
            false,
            |ui| {
                ui.label(
                    RichText::new(strings.pick(
                        "The foreground service holds a wake lock, keeps Wi-Fi awake and is exempt from battery optimization. The notification keeps boosting alive with the screen off.",
                        "Ön plan servisi wake lock tutar, Wi-Fi'yi açık tutar ve pil optimizasyonundan muaftır. Bildirim, ekran kapalıyken boost'un sürmesini sağlar.",
                        "Сервис удерживает wake lock и не оптимизируется системой.",
                    ))
                    .size(10.5)
                    .color(muted(ui)),
                );
                ui.add_space(4.0);
                let response = ui.checkbox(
                    &mut self.settings.autostart,
                    strings.pick(
                        "Start boosting automatically after boot",
                        "Açılışta otomatik boost başlat",
                        "Авто-запуск после загрузки",
                    ),
                );
                if response.changed() {
                    changed = true;
                }
                ui.add_space(4.0);
                if ui
                    .button(strings.pick(
                        "Open battery settings",
                        "Pil ayarlarını aç",
                        "Настройки батареи",
                    ))
                    .clicked()
                {
                    action = Some(Action::Battery);
                }
            },
        );

        section(
            ui,
            "scheduler",
            Icon::Clock,
            strings.pick("Scheduler", "Zamanlayıcı", "Планировщик"),
            false,
            |ui| {
                let response = ui.checkbox(
                    &mut self.settings.enable_scheduler,
                    strings.pick(
                        "Run boost only during a time window",
                        "Sadece belirli saat aralığında boostla",
                        "Буст только в заданном окне",
                    ),
                );
                if response.changed() {
                    changed = true;
                }
                if self.settings.enable_scheduler {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(strings.pick("Start", "Başlangıç", "Начало")).size(10.5),
                        );
                        if ui
                            .add(
                                egui::DragValue::new(&mut self.settings.scheduler_start_hour)
                                    .range(0..=23)
                                    .suffix(":00"),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                        ui.label(RichText::new(strings.pick("End", "Bitiş", "Конец")).size(10.5));
                        if ui
                            .add(
                                egui::DragValue::new(&mut self.settings.scheduler_end_hour)
                                    .range(0..=23)
                                    .suffix(":00"),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    });
                }
            },
        );

        section(
            ui,
            "inventory_settings",
            Icon::Box,
            strings.pick(
                "Inventory & pricing",
                "Envanter & fiyatlandırma",
                "Инвентарь и цены",
            ),
            false,
            |ui| {
                ui.label(
                    RichText::new(strings.pick("Display currency:", "Para birimi:", "Валюта:"))
                        .size(10.5),
                );
                egui::ComboBox::from_id_salt("display_currency")
                    .width(140.0)
                    .selected_text(match self.settings.display_currency {
                        DisplayCurrency::Usd => "USD ($)",
                        DisplayCurrency::Try => "TRY (₺)",
                        DisplayCurrency::Eur => "EUR (€)",
                        DisplayCurrency::Rub => "RUB (₽)",
                        DisplayCurrency::Gbp => "GBP (£)",
                    })
                    .show_ui(ui, |ui| {
                        for (value, label) in [
                            (DisplayCurrency::Usd, "USD ($)"),
                            (DisplayCurrency::Try, "TRY (₺)"),
                            (DisplayCurrency::Eur, "EUR (€)"),
                            (DisplayCurrency::Rub, "RUB (₽)"),
                            (DisplayCurrency::Gbp, "GBP (£)"),
                        ] {
                            if ui
                                .selectable_value(&mut self.settings.display_currency, value, label)
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });

                ui.add_space(4.0);
                ui.label(
                    RichText::new(strings.pick(
                        "Price strategy:",
                        "Fiyat stratejisi:",
                        "Стратегия цены:",
                    ))
                    .size(10.5),
                );
                egui::ComboBox::from_id_salt("sell_strategy")
                    .width(180.0)
                    .selected_text(match self.settings.sell_strategy {
                        SellStrategy::Undercut => {
                            strings.pick("Undercut", "Altına kır", "Ниже рынка")
                        }
                        SellStrategy::QuickSell => {
                            strings.pick("Quick sell", "Hızlı sat", "Быстрая продажа")
                        }
                        SellStrategy::MarketPrice => {
                            strings.pick("Market price", "Pazar fiyatı", "Цена рынка")
                        }
                        SellStrategy::CustomOffset => {
                            strings.pick("Custom offset", "Özel ofset", "Свой отступ")
                        }
                        SellStrategy::HighestBuyOrder => {
                            strings.pick("Highest buy order", "En yüksek alım emri", "Лучший ордер")
                        }
                    })
                    .show_ui(ui, |ui| {
                        for (value, label) in [
                            (SellStrategy::Undercut, "Undercut"),
                            (SellStrategy::QuickSell, "Quick sell"),
                            (SellStrategy::MarketPrice, "Market price"),
                            (SellStrategy::CustomOffset, "Custom offset"),
                            (SellStrategy::HighestBuyOrder, "Highest buy order"),
                        ] {
                            if ui
                                .selectable_value(&mut self.settings.sell_strategy, value, label)
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
                if self.settings.sell_strategy == SellStrategy::CustomOffset {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(strings.pick("Offset:", "Ofset:", "Отступ:")).size(10.5),
                        );
                        if ui
                            .add(
                                egui::DragValue::new(&mut self.settings.sell_custom_offset)
                                    .range(-95.0..=95.0)
                                    .speed(0.5)
                                    .suffix(" %"),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    });
                }

                ui.add_space(4.0);
                let response = ui.checkbox(
                    &mut self.settings.auto_refresh_inventories_on_launch,
                    strings.pick(
                        "Refresh inventories on launch",
                        "Açılışta envanterleri yenile",
                        "Обновлять инвентарь при запуске",
                    ),
                );
                if response.changed() {
                    changed = true;
                }
                if self.settings.auto_refresh_inventories_on_launch {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(strings.pick(
                                "Startup delay (s):",
                                "Açılış gecikmesi (sn):",
                                "Задержка (с):",
                            ))
                            .size(10.5),
                        );
                        if ui
                            .add(
                                egui::DragValue::new(
                                    &mut self.settings.startup_inventory_delay_secs,
                                )
                                .range(0..=600),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                        ui.label(
                            RichText::new(strings.pick(
                                "Stagger (s):",
                                "Hesap aralığı (sn):",
                                "Интервал (с):",
                            ))
                            .size(10.5),
                        );
                        if ui
                            .add(
                                egui::DragValue::new(
                                    &mut self.settings.startup_inventory_stagger_secs,
                                )
                                .range(0..=120),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    });
                }

                let response = ui.checkbox(
                    &mut self.settings.price_history_enabled,
                    strings.pick(
                        "Keep price history",
                        "Fiyat geçmişini tut",
                        "Хранить историю цен",
                    ),
                );
                if response.changed() {
                    changed = true;
                }

                let response = ui.checkbox(
                    &mut self.settings.auto_sell_enabled,
                    strings.pick(
                        "Auto-sell cheap items",
                        "Ucuz eşyaları otomatik sat",
                        "Авто-продажа дешёвых предметов",
                    ),
                );
                if response.changed() {
                    changed = true;
                }
                if self.settings.auto_sell_enabled {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(strings.pick("Min price:", "Min fiyat:", "Мин. цена:"))
                                .size(10.5),
                        );
                        if ui
                            .add(
                                egui::DragValue::new(&mut self.settings.auto_sell_threshold)
                                    .range(0.0..=100.0)
                                    .speed(0.05)
                                    .suffix(" $"),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    });
                    let response = ui.checkbox(
                        &mut self.settings.auto_sell_cards_only,
                        strings.pick("Cards only", "Sadece kartlar", "Только карты"),
                    );
                    if response.changed() {
                        changed = true;
                    }
                }
            },
        );

        section(
            ui,
            "proxy_pool",
            Icon::Globe,
            strings.pick("Proxy pool", "Proxy havuzu", "Пул прокси"),
            false,
            |ui| {
                ui.label(
                    RichText::new(strings.pick(
                        "One proxy per line (socks5:// or http://).",
                        "Her satıra bir proxy (socks5:// veya http://).",
                        "Один прокси на строку (socks5:// или http://).",
                    ))
                    .size(10.0)
                    .color(muted(ui)),
                );
                if ui
                    .add(
                        egui::TextEdit::multiline(&mut self.proxy_pool_text)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .hint_text("socks5://user:pass@host:port"),
                    )
                    .changed()
                {
                    self.settings.proxy_pool = self
                        .proxy_pool_text
                        .lines()
                        .map(|line| line.trim().to_string())
                        .filter(|line| !line.is_empty())
                        .collect();
                    changed = true;
                }
                let response = ui.checkbox(
                    &mut self.settings.proxy_failover_enabled,
                    strings.pick(
                        "Failover to the next proxy",
                        "Sonraki proxy'ye geç",
                        "Переключаться на следующий прокси",
                    ),
                );
                if response.changed() {
                    changed = true;
                }
            },
        );

        section(
            ui,
            "discord",
            Icon::Send,
            strings.pick("Discord webhook", "Discord webhook", "Discord вебхук"),
            false,
            |ui| {
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.settings.discord_webhook_url)
                            .hint_text("https://discord.com/api/webhooks/...")
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    changed = true;
                }
                for (value, label) in [
                    (
                        &mut self.settings.discord_notify_cards,
                        strings.pick("Card drops", "Kart düşmeleri", "Выпадение карт"),
                    ),
                    (
                        &mut self.settings.discord_notify_errors,
                        strings.pick("Errors", "Hatalar", "Ошибки"),
                    ),
                    (
                        &mut self.settings.discord_notify_status,
                        strings.pick("Status changes", "Durum değişiklikleri", "Смена статуса"),
                    ),
                ] {
                    if ui.checkbox(value, label).changed() {
                        changed = true;
                    }
                }
            },
        );

        section(
            ui,
            "telegram",
            Icon::Send,
            strings.pick("Telegram", "Telegram", "Telegram"),
            false,
            |ui| {
                let response = ui.checkbox(
                    &mut self.settings.telegram_enabled,
                    strings.pick(
                        "Enable Telegram notifications",
                        "Telegram bildirimlerini etkinleştir",
                        "Включить уведомления Telegram",
                    ),
                );
                if response.changed() {
                    changed = true;
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.telegram_bot_token)
                        .password(true)
                        .hint_text(strings.pick("Bot token", "Bot token", "Токен бота"))
                        .desired_width(f32::INFINITY),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.telegram_chat_id)
                        .hint_text(strings.pick("Chat ID", "Chat ID", "Chat ID"))
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(strings.pick("Bot language:", "Bot dili:", "Язык бота:"))
                            .size(10.5),
                    );
                    for (language, label) in [
                        (Language::English, "EN"),
                        (Language::Turkish, "TR"),
                        (Language::Russian, "RU"),
                    ] {
                        if ui
                            .selectable_label(self.settings.telegram_language == language, label)
                            .clicked()
                        {
                            self.settings.telegram_language = language;
                            changed = true;
                        }
                    }
                });
                for (value, label) in [
                    (
                        &mut self.settings.telegram_notify_cards,
                        strings.pick("Card drops", "Kart düşmeleri", "Выпадение карт"),
                    ),
                    (
                        &mut self.settings.telegram_notify_afk,
                        strings.pick("AFK replies", "AFK yanıtları", "AFK-ответы"),
                    ),
                    (
                        &mut self.settings.telegram_notify_status,
                        strings.pick("Status changes", "Durum değişiklikleri", "Смена статуса"),
                    ),
                ] {
                    if ui.checkbox(value, label).changed() {
                        changed = true;
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(strings.pick(
                            "Send test message",
                            "Test mesajı gönder",
                            "Отправить тест",
                        ))
                        .clicked()
                    {
                        action = Some(Action::TelegramTest);
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(strings.pick(
                        "Commands: /start /stop /restart /list /add /remove /guard /help",
                        "Komutlar: /start /stop /restart /list /add /remove /guard /help",
                        "Команды: /start /stop /restart /list /add /remove /guard /help",
                    ))
                    .size(10.0)
                    .color(muted(ui)),
                );
                ui.label(
                    RichText::new(strings.pick(
                        "Use one bot token in only one running instance; a second poller causes Telegram 409 conflicts.",
                        "Aynı bot token'ını yalnızca tek çalışan örnekte kullanın; ikinci poller Telegram 409 çakışması yaratır.",
                        "Используйте токен бота только в одном экземпляре.",
                    ))
                    .size(10.0)
                    .color(theme::warning(ui)),
                );
            },
        );

        section(
            ui,
            "afk_automation",
            Icon::Send,
            strings.pick(
                "AFK auto-reply & scheduler",
                "AFK otomatik yanıt & zamanlayıcı",
                "AFK-ответы и расписание",
            ),
            false,
            |ui| {
                if ui
                    .checkbox(
                        &mut self.settings.afk_auto_reply,
                        strings.pick("AFK auto-reply", "AFK otomatik yanıt", "AFK-автоответ"),
                    )
                    .changed()
                {
                    changed = true;
                }
                if self.settings.afk_auto_reply {
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut self.settings.afk_reply_message)
                                .hint_text(strings.pick(
                                    "AFK reply message",
                                    "AFK yanıt mesajı",
                                    "Сообщение AFK",
                                ))
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(strings.pick(
                                "Cooldown (min):",
                                "Bekleme (dk):",
                                "Задержка (мин):",
                            ))
                            .size(10.5),
                        );
                        if ui
                            .add(
                                egui::DragValue::new(&mut self.settings.afk_cooldown_mins)
                                    .range(0..=120),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    });
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .checkbox(
                            &mut self.settings.scheduled_consolidate_enabled,
                            strings.pick(
                                "Scheduled consolidate",
                                "Zamanlı toplama",
                                "Сбор по расписанию",
                            ),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    if self.settings.scheduled_consolidate_enabled {
                        ui.add(
                            egui::DragValue::new(&mut self.settings.scheduled_consolidate_hour)
                                .range(0..=23)
                                .suffix(":00"),
                        );
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .checkbox(
                            &mut self.settings.scheduled_autosell_enabled,
                            strings.pick(
                                "Scheduled auto-sell",
                                "Zamanlı otomatik satış",
                                "Автопродажа по расписанию",
                            ),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    if self.settings.scheduled_autosell_enabled {
                        ui.add(
                            egui::DragValue::new(&mut self.settings.scheduled_autosell_hour)
                                .range(0..=23)
                                .suffix(":00"),
                        );
                    }
                });
            },
        );

        section(
            ui,
            "auto_sell_rules",
            Icon::Coin,
            strings.pick(
                "Auto-sell rules",
                "Otomatik satış kuralları",
                "Правила автопродажи",
            ),
            false,
            |ui| {
                if ui
                    .checkbox(
                        &mut self.settings.auto_sell_enabled,
                        strings.pick(
                            "Enable smart auto-sell",
                            "Akıllı otomatik satışı etkinleştir",
                            "Включить умную автопродажу",
                        ),
                    )
                    .changed()
                {
                    changed = true;
                }
                if self.settings.auto_sell_enabled {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(strings.pick(
                                "Min price ($):",
                                "Min fiyat ($):",
                                "Мин. цена ($):",
                            ))
                            .size(10.5),
                        );
                        if ui
                            .add(
                                egui::DragValue::new(&mut self.settings.auto_sell_threshold)
                                    .range(0.0..=1000.0)
                                    .speed(0.01)
                                    .max_decimals(2),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                        ui.label(
                            RichText::new(strings.pick(
                                "Daily limit:",
                                "Günlük limit:",
                                "Дневной лимит:",
                            ))
                            .size(10.5),
                        );
                        if ui
                            .add(
                                egui::DragValue::new(&mut self.settings.auto_sell_daily_limit)
                                    .range(0..=1000),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    });
                    for (value, label) in [
                        (
                            &mut self.settings.auto_sell_cards_only,
                            strings.pick("Cards only", "Sadece kartlar", "Только карты"),
                        ),
                        (
                            &mut self.settings.auto_sell_duplicates_only,
                            strings.pick("Duplicates only", "Sadece kopyalar", "Только дубли"),
                        ),
                    ] {
                        if ui.checkbox(value, label).changed() {
                            changed = true;
                        }
                    }
                    ui.label(
                        RichText::new(strings.pick(
                            "Game name filter (comma separated, empty = all)",
                            "Oyun adı filtresi (virgülle, boş = tümü)",
                            "Фильтр игр (через запятую)",
                        ))
                        .size(10.5)
                        .color(muted(ui)),
                    );
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.settings.auto_sell_game_filter)
                                .hint_text("Counter-Strike 2, Dota 2")
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(strings.pick(
                                "Listing strategy:",
                                "İlan stratejisi:",
                                "Стратегия лота:",
                            ))
                            .size(10.5),
                        );
                        let strategy_label = |value: SellStrategy| -> &str {
                            match value {
                                SellStrategy::Undercut => {
                                    strings.pick("Undercut", "Altına kır", "Ниже рынка")
                                }
                                SellStrategy::QuickSell => {
                                    strings.pick("Quick sell", "Hızlı sat", "Быстро")
                                }
                                SellStrategy::MarketPrice => {
                                    strings.pick("Market price", "Pazar fiyatı", "Цена рынка")
                                }
                                SellStrategy::CustomOffset => {
                                    strings.pick("Custom offset", "Özel ofset", "Свой отступ")
                                }
                                SellStrategy::HighestBuyOrder => strings.pick(
                                    "Highest buy order",
                                    "En yüksek alım",
                                    "Лучший ордер",
                                ),
                            }
                        };
                        egui::ComboBox::from_id_salt("settings_sell_strategy")
                            .width(150.0)
                            .selected_text(strategy_label(self.settings.sell_strategy))
                            .show_ui(ui, |ui| {
                                for option in [
                                    SellStrategy::Undercut,
                                    SellStrategy::QuickSell,
                                    SellStrategy::MarketPrice,
                                    SellStrategy::CustomOffset,
                                    SellStrategy::HighestBuyOrder,
                                ] {
                                    if ui
                                        .selectable_value(
                                            &mut self.settings.sell_strategy,
                                            option,
                                            strategy_label(option),
                                        )
                                        .clicked()
                                    {
                                        changed = true;
                                    }
                                }
                            });
                        if self.settings.sell_strategy == SellStrategy::CustomOffset {
                            if ui
                                .add(
                                    egui::DragValue::new(&mut self.settings.sell_custom_offset)
                                        .range(-95.0..=95.0)
                                        .speed(0.5)
                                        .suffix(" %"),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
                }
            },
        );

        section(
            ui,
            "automation_sync",
            Icon::Globe,
            strings.pick(
                "Automation & sync",
                "Otomasyon & senkron",
                "Автоматизация и синхронизация",
            ),
            false,
            |ui| {
                if ui
                    .checkbox(
                        &mut self.settings.auto_claim_free_games,
                        strings.pick(
                            "Auto-claim free games",
                            "Ücretsiz oyunları otomatik al",
                            "Авто-получение бесплатных игр",
                        ),
                    )
                    .changed()
                {
                    changed = true;
                }
                if self.settings.auto_claim_free_games {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(strings.pick(
                                "Interval (min):",
                                "Aralık (dk):",
                                "Интервал (мин):",
                            ))
                            .size(10.5),
                        );
                        if ui
                            .add(
                                egui::DragValue::new(&mut self.settings.auto_claim_interval_mins)
                                    .range(30..=1440),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    });
                }
                for (value, label) in [
                    (
                        &mut self.settings.account_health_check_enabled,
                        strings.pick(
                            "Account health checks",
                            "Hesap sağlık denetimi",
                            "Проверка здоровья",
                        ),
                    ),
                    (
                        &mut self.settings.auto_switch_drops,
                        strings.pick(
                            "Auto-switch drops",
                            "Otomatik drop geçişi",
                            "Авто-переключение дропов",
                        ),
                    ),
                    (
                        &mut self.settings.auto_send_drops_to_main,
                        strings.pick(
                            "Auto-send drops to main",
                            "Drop'ları ana hesaba gönder",
                            "Дропы на основной",
                        ),
                    ),
                ] {
                    if ui.checkbox(value, label).changed() {
                        changed = true;
                    }
                }
                ui.label(
                    RichText::new("Steam Web API key")
                        .size(10.5)
                        .color(muted(ui)),
                );
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.settings.steam_web_api_key)
                            .password(true)
                            .hint_text("XXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX")
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    changed = true;
                }
            },
        );

        section(
            ui,
            "data_export",
            Icon::Store,
            strings.pick("Data export", "Veri dışa aktarımı", "Экспорт данных"),
            false,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(strings.pick("Card drops CSV", "Kart düşüşleri CSV", "CSV дропов"))
                        .clicked()
                    {
                        action = Some(Action::ExportCardDropsCsv);
                    }
                    if ui
                        .button(strings.pick("Accounts CSV", "Hesaplar CSV", "CSV аккаунтов"))
                        .clicked()
                    {
                        action = Some(Action::ExportAccountsCsv);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(strings.pick(
                            "Export config",
                            "Config dışa aktar",
                            "Экспорт конфига",
                        ))
                        .clicked()
                    {
                        action = Some(Action::Export);
                    }
                    if ui
                        .button(strings.pick("Import config", "Config içe aktar", "Импорт конфига"))
                        .clicked()
                    {
                        action = Some(Action::Import);
                    }
                });
            },
        );

        section(
            ui,
            "diagnostics_settings",
            Icon::Wrench,
            strings.pick("Diagnostics", "Tanılama", "Диагностика"),
            false,
            |ui| {
                let status = crate::service_status();
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(strings.pick("Service:", "Servis:", "Сервис:"))
                            .size(10.5)
                            .color(muted(ui)),
                    );
                    ui.label(
                        RichText::new(localize_status(strings, &status))
                            .size(10.5)
                            .color(status_color(ui, &status)),
                    );
                });
                let boosting = status.to_lowercase().contains("boost");
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(strings.pick(
                            "Wake / Wi-Fi lock:",
                            "Wake / Wi-Fi kilidi:",
                            "Wake / Wi-Fi lock:",
                        ))
                        .size(10.5)
                        .color(muted(ui)),
                    );
                    ui.label(
                        RichText::new(if boosting {
                            strings.pick("held", "tutuluyor", "удерживается")
                        } else {
                            strings.pick("idle", "boşta", "неактивен")
                        })
                        .size(10.5)
                        .color(if boosting {
                            theme::success(ui)
                        } else {
                            muted(ui)
                        }),
                    );
                });
                ui.label(
                    RichText::new(format!(
                        "Logcat: SupBoost · {}",
                        supbooster_core::paths::config_dir()
                            .join("booster_config.json")
                            .display()
                    ))
                    .size(9.5)
                    .color(muted(ui)),
                );
                ui.label(
                    RichText::new(format!(
                        "{} {}",
                        strings.pick(
                            "Credentials encrypted:",
                            "Kimlik bilgileri şifreli:",
                            "Учётные данные зашифрованы:",
                        ),
                        if self.settings.encrypt_credentials {
                            strings.pick("yes", "evet", "да")
                        } else {
                            strings.pick("no", "hayır", "нет")
                        }
                    ))
                    .size(9.5)
                    .color(muted(ui)),
                );

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .small_button(strings.pick("Probe CM", "CM dene", "Проверить CM"))
                        .clicked()
                    {
                        action = Some(Action::ProbeCm);
                    }
                    if ui
                        .small_button(strings.pick("Probe HTTPS", "HTTPS dene", "Проверить HTTPS"))
                        .clicked()
                    {
                        action = Some(Action::ProbeHttps);
                    }
                    if ui
                        .small_button(strings.pick(
                            "Open battery settings",
                            "Pil ayarlarını aç",
                            "Настройки батареи",
                        ))
                        .clicked()
                    {
                        action = Some(Action::Battery);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if icons::button(
                        ui,
                        Icon::Store,
                        strings.pick("Import config", "Config içe aktar", "Импорт конфига"),
                        accent(ui),
                    ) {
                        action = Some(Action::Import);
                    }
                    if icons::button(
                        ui,
                        Icon::Send,
                        strings.pick("Export config", "Config dışa aktar", "Экспорт конфига"),
                        accent(ui),
                    ) {
                        action = Some(Action::Export);
                    }
                });

                if !self.log.lock().unwrap().is_empty() {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(strings.pick("Session log", "Oturum günlüğü", "Журнал"))
                                .size(11.0)
                                .strong(),
                        );
                        if ui
                            .small_button(strings.pick("Clear", "Temizle", "Очистить"))
                            .clicked()
                        {
                            action = Some(Action::ClearLog);
                        }
                    });
                    let entries: Vec<String> = self.log.lock().unwrap().clone();
                    egui::ScrollArea::vertical()
                        .id_salt("settings_session_log")
                        .max_height(120.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for line in entries.iter().rev().take(30) {
                                ui.label(RichText::new(line).size(9.5).color(muted(ui)));
                            }
                        });
                }

                let service_logs = crate::log_lines(30);
                if !service_logs.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(strings.pick(
                            "Service log",
                            "Servis günlüğü",
                            "Журнал сервиса",
                        ))
                        .size(11.0)
                        .strong(),
                    );
                    egui::ScrollArea::vertical()
                        .id_salt("settings_service_log")
                        .max_height(150.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for (level, line) in service_logs.iter().rev() {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(level).size(9.0).color(muted(ui)));
                                    ui.label(RichText::new(line).size(9.5));
                                });
                            }
                        });
                }
            },
        );

        section(
            ui,
            "device_notifications",
            Icon::Card,
            strings.pick(
                "Device notifications",
                "Cihaz bildirimleri",
                "Уведомления устройства",
            ),
            true,
            |ui| {
                ui.label(
                    RichText::new(strings.pick(
                        "Native Android notifications. A card drop shows the account, card and price.",
                        "Yerel Android bildirimleri. Kart düşüşünde hesap, kart ve fiyat görünür.",
                        "Системные уведомления Android. В дропе видны аккаунт, карточка и цена.",
                    ))
                    .size(10.0)
                    .color(muted(ui)),
                );
                if ui
                    .checkbox(
                        &mut self.settings.mobile_notify_drops,
                        strings.pick(
                            "Card drop alerts",
                            "Kart düşüş bildirimleri",
                            "Оповещения о карточках",
                        ),
                    )
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .checkbox(
                        &mut self.settings.mobile_notify_errors,
                        strings.pick(
                            "Error alerts",
                            "Hata bildirimleri",
                            "Оповещения об ошибках",
                        ),
                    )
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .checkbox(
                        &mut self.settings.mobile_notify_status,
                        strings.pick(
                            "Status alerts (chatty)",
                            "Durum bildirimleri (sık)",
                            "Оповещения о состоянии (частые)",
                        ),
                    )
                    .changed()
                {
                    changed = true;
                }
                ui.add_space(4.0);
                if icons::button(
                    ui,
                    Icon::Send,
                    strings.pick(
                        "Send test notification",
                        "Test bildirimi gönder",
                        "Отправить тестовое уведомление",
                    ),
                    accent(ui),
                ) {
                    crate::test_notification();
                }
                if !supbooster_core::notifications::sink_ready() {
                    ui.label(
                        RichText::new(strings.pick(
                            "Start boosting first: the notification bridge lives in the booster service.",
                            "Önce boost'u başlatın: bildirim köprüsü boost servisinde çalışır.",
                            "Сначала запустите буст: мост уведомлений работает в сервисе буста.",
                        ))
                        .size(9.5)
                        .color(theme::warning(ui)),
                    );
                }
                ui.label(
                    RichText::new(strings.pick(
                        "If notifications stay silent, allow them for SupBoost in Android settings.",
                        "Bildirim gelmiyorsa Android ayarlarından SupBoost'a izin verin.",
                        "Если уведомления не приходят, разрешите их для SupBoost в настройках Android.",
                    ))
                    .size(9.0)
                    .color(muted(ui)),
                );
            },
        );

        #[cfg(target_os = "android")]
        {
            ui.add_space(6.0);
            let remote = crate::remote::status();
            section(
                ui,
                "remote",
                Icon::Link,
                strings.pick("Mobile Connection", "Mobil Ba�Ylant�", "Mobile Connection"),
                false,
                |ui| {
                    if ui
                        .checkbox(
                            &mut self.settings.remote_enabled,
                            strings.pick(
                                "Enable remote control from PC",
                                "PC'den uzaktan y�netimi a�",
                                "Enable remote control from PC",
                            ),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .checkbox(
                            &mut self.settings.remote_confirm_destructive,
                            strings.pick(
                                "Ask before destructive actions",
                                "Y�k�c� i�Ylemlerde onay iste",
                                "Ask before destructive actions",
                            ),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .checkbox(
                            &mut self.settings.remote_allow_wan,
                            strings.pick(
                                "Allow internet (Tailscale) access",
                                "�nternet (Tailscale) eri�Yimine izin ver",
                                "Allow internet (Tailscale) access",
                            ),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Port").size(10.5).color(muted(ui)));
                        if ui
                            .add(
                                egui::DragValue::new(&mut self.settings.remote_port)
                                    .range(1024..=65535),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    });

                    if !self.settings.remote_enabled && !remote.enabled {
                        ui.label(
                            RichText::new(strings.pick(
                                "Remote control is off.",
                                "Uzaktan y�netim kapal�.",
                                "Remote control is off.",
                            ))
                            .size(10.0)
                            .color(muted(ui)),
                        );
                        return;
                    }

                    if let Some(error) = &remote.last_error {
                        ui.label(RichText::new(error).size(10.0).color(theme::danger(ui)));
                    }
                    if remote.running {
                        ui.label(
                            RichText::new(format!(
                                "{} {}",
                                strings.pick(
                                    "Listening on port",
                                    "Dinlenen port",
                                    "Listening on port"
                                ),
                                remote.port
                            ))
                            .size(10.5)
                            .color(theme::success(ui)),
                        );
                    } else {
                        ui.label(
                            RichText::new(strings.pick(
                                "Starting...",
                                "Ba�Ylat�l�yor...",
                                "Starting...",
                            ))
                            .size(10.5)
                            .color(theme::warning(ui)),
                        );
                    }
                    if !remote.lan_addrs.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "{}: {}",
                                strings.pick("Address", "Adres", "Address"),
                                remote.lan_addrs.join("  �  ")
                            ))
                            .size(10.0)
                            .color(muted(ui)),
                        );
                    }

                    ui.add_space(4.0);
                    if let Some(code) = &remote.pair_code {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(strings.pick(
                                    "Pairing code:",
                                    "E�Yle�Ytirme kodu:",
                                    "Pairing code:",
                                ))
                                .size(11.0),
                            );
                            ui.label(RichText::new(code).size(20.0).strong().color(accent(ui)));
                            ui.label(
                                RichText::new(format!("({}s)", remote.pair_seconds_left))
                                    .size(9.0)
                                    .color(muted(ui)),
                            );
                        });
                    } else {
                        ui.label(
                            RichText::new(strings.pick(
                                "No active pairing code.",
                                "Aktif e�Yle�Ytirme kodu yok.",
                                "No active pairing code.",
                            ))
                            .size(10.0)
                            .color(muted(ui)),
                        );
                    }
                    if ui
                        .button(strings.pick(
                            "New pairing code",
                            "Yeni e�Yle�Ytirme kodu",
                            "New pairing code",
                        ))
                        .clicked()
                    {
                        crate::remote::rotate_pair_code();
                    }

                    if !remote.devices.is_empty() {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(strings.pick(
                                "Paired PCs",
                                "E�Yle�Yen PC'ler",
                                "Paired PCs",
                            ))
                            .size(11.0)
                            .strong(),
                        );
                        for device in &remote.devices {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{}  �  {}  �  {}  �  {}",
                                        device.name,
                                        device.id,
                                        device.created_at,
                                        device.last_seen.as_deref().unwrap_or("-")
                                    ))
                                    .size(10.0),
                                );
                                let mut trusted = device.trusted;
                                if ui
                                    .checkbox(
                                        &mut trusted,
                                        strings.pick("trusted", "g�venilir", "trusted"),
                                    )
                                    .changed()
                                {
                                    crate::remote::set_device_trusted(&device.id, trusted);
                                }
                                if ui
                                    .button(strings.pick("Revoke", "�ptal", "Revoke"))
                                    .clicked()
                                {
                                    crate::remote::revoke_device(&device.id);
                                }
                            });
                        }
                    }

                    if let Some(fingerprint) = &remote.fingerprint {
                        ui.label(
                            RichText::new(strings.pick(
                                "Certificate fingerprint:",
                                "Sertifika parmak izi:",
                                "Certificate fingerprint:",
                            ))
                            .size(9.0)
                            .color(muted(ui)),
                        );
                        ui.label(RichText::new(fingerprint).size(8.5).color(muted(ui)));
                    }
                    ui.label(
                        RichText::new(format!("Server ID: {}", remote.server_id))
                            .size(8.5)
                            .color(muted(ui)),
                    );
                    ui.label(
                        RichText::new(strings.pick(
                            "Internet access: install Tailscale on both devices. The pairing code and certificate pinning still apply.",
                            "�nternet eri�Yimi i�in iki cihaza da Tailscale kurun. E�Yle�Ytirme kodu ve sertifika sabitleme yine ge�Yerli.",
                            "Internet access: install Tailscale on both devices.",
                        ))
                        .size(9.0)
                        .color(muted(ui)),
                    );
                },
            );
        }

        if let Some(value) = preset {
            apply_preset(&mut self.settings, value);
            changed = true;
        }
        if changed {
            self.mark_dirty();
        }
        if let Some(action) = action {
            self.run_action(action, ui.ctx());
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_secs(1));

        // The PC can rewrite settings over the remote protocol. The service
        // bumps the revision after every save, so reload the UI copy without
        // waiting for an app restart. Local saves bump the revision too; the
        // reloaded values are identical in that case.
        #[cfg(target_os = "android")]
        {
            let remote_rev = crate::remote::settings_rev();
            if remote_rev != self.settings_rev {
                self.settings_rev = remote_rev;
                let mut reloaded = crate::load_settings();
                if reloaded.theme_mode == ThemeMode::HyperGlass {
                    reloaded.theme_mode = ThemeMode::Dark;
                }
                self.settings = reloaded;
                self.settings_dirty = false;
                self.settings_dirty_at = None;
                self.main_steam_id_text = if self.settings.auto_send_main_steam_id > 0 {
                    self.settings.auto_send_main_steam_id.to_string()
                } else {
                    String::new()
                };
                self.proxy_pool_text = self.settings.proxy_pool.join("\n");
                self.trade_url_text = self.settings.auto_send_main_trade_url.clone();
                self.inventory_sell_strategy = self.settings.sell_strategy;
                self.inventory_sell_offset = self.settings.sell_custom_offset;
                self.last_theme = None;
                push_log(
                    &self.log,
                    "Settings reloaded (changed on the phone or from the PC).",
                );
            }
        }

        // `zoom_factor` multiplies the native device scale instead of replacing
        // `pixels_per_point`. Writing pixels_per_point directly fed the new
        // window size back into winit on Android: the UI grew while the slider
        // moved left and glyph edges were sampled at unstable scales.
        let zoom = self.settings.ui_scale.clamp(0.8, 1.5);
        if (ctx.zoom_factor() - zoom).abs() > 0.001 {
            ctx.set_zoom_factor(zoom);
        }

        let system_dark = !matches!(ctx.system_theme(), Some(egui::Theme::Light));
        let signature: ThemeSignature = (
            self.settings.theme_mode,
            self.settings.custom_colors.surface,
            self.settings.custom_colors.text,
            self.settings.custom_colors.accent,
            system_dark,
        );
        if self.last_theme != Some(signature) {
            theme::apply(ctx, self.settings.theme_mode, &self.settings.custom_colors);
            self.last_theme = Some(signature);
        }

        let compact = self.settings.compact_mode;
        ctx.style_mut(|style| {
            style.spacing.item_spacing = if compact {
                egui::vec2(6.0, 3.0)
            } else {
                egui::vec2(8.0, 6.0)
            };
        });

        let strings = get_strings(self.settings.language);
        let panel_fill = ctx.style().visuals.panel_fill;

        egui::TopBottomPanel::top("supboost_top")
            .frame(
                egui::Frame::none()
                    .fill(panel_fill)
                    .inner_margin(egui::Margin {
                        left: 12.0,
                        right: 12.0,
                        top: 14.0 + self.status_bar_dp,
                        bottom: 8.0,
                    }),
            )
            .show(ctx, |ui| self.top_bar(ui, &strings));

        egui::TopBottomPanel::bottom("supboost_nav")
            .frame(
                egui::Frame::none()
                    .fill(panel_fill)
                    .inner_margin(egui::Margin::symmetric(4.0, 4.0)),
            )
            .show(ctx, |ui| self.bottom_nav(ui, &strings));

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(panel_fill)
                    .inner_margin(egui::Margin::symmetric(10.0, 8.0)),
            )
            .show(ctx, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                egui::ScrollArea::vertical()
                    .id_salt(("supboost_scroll", self.tab, self.selected_account))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        match self.tab {
                            Tab::Dashboard => self.dashboard_tab(ui, &strings),
                            Tab::Drops => self.drops_tab(ui, &strings),
                            Tab::Inventory => self.inventory_tab(ui, &strings),
                            Tab::Trade => self.trade_tab(ui, &strings),
                            Tab::Accounts => self.accounts_tab(ui, &strings),
                            Tab::Logs => self.logs_tab(ui, &strings),
                            Tab::Bot => self.bot_tab(ui, &strings),
                            Tab::Pc => self.pc_view.draw(ui, &strings),
                            Tab::Settings => self.settings_tab(ui, &strings),
                        }
                        ui.add_space(24.0);
                    });
            });

        if self.settings_dirty
            && self
                .settings_dirty_at
                .map(|at| at.elapsed() >= Duration::from_millis(700))
                .unwrap_or(true)
        {
            crate::save_settings(&self.settings);
            self.settings_dirty = false;
            self.settings_dirty_at = None;
        }
    }
}

/// Paints a Steam login QR code from the qrcode module matrix.
fn draw_qr(ui: &mut egui::Ui, modules: &[qrcode::Color], width: usize) {
    if width == 0 || modules.len() < width * width {
        return;
    }
    let side = ui.available_width().clamp(150.0, 250.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::hover());
    ui.painter().rect_filled(rect, 8.0, Color32::WHITE);
    let inner = rect.shrink(10.0);
    let cell = inner.width() / width as f32;
    for row in 0..width {
        for column in 0..width {
            if matches!(modules[row * width + column], qrcode::Color::Dark) {
                let module_rect = Rect::from_min_size(
                    egui::pos2(
                        inner.left() + column as f32 * cell,
                        inner.top() + row as f32 * cell,
                    ),
                    Vec2::splat(cell + 0.3),
                );
                ui.painter().rect_filled(module_rect, 0.0, Color32::BLACK);
            }
        }
    }
}

fn start_store_search(
    query: String,
    results: Arc<Mutex<Vec<(u32, String)>>>,
    busy: Arc<AtomicBool>,
    ctx: egui::Context,
) {
    busy.store(true, Ordering::SeqCst);
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        if let Ok(runtime) = runtime {
            let raw = runtime.block_on(supbooster_core::telegram::search_steam_games(&query));
            let mut mapped = Vec::new();
            for value in raw {
                if let (Some(app_id), Some(name)) = (
                    value.get("app_id").and_then(|id| id.as_u64()),
                    value.get("name").and_then(|name| name.as_str()),
                ) {
                    mapped.push((app_id as u32, name.to_string()));
                }
            }
            if let Ok(mut guard) = results.lock() {
                *guard = mapped;
            }
        }
        busy.store(false, Ordering::SeqCst);
        ctx.request_repaint();
    });
}

fn persona_label(strings: &Strings, persona: PersonaState) -> &'static str {
    match persona {
        PersonaState::Online => strings.pick("Online", "Çevrimiçi", "В сети"),
        PersonaState::Invisible => strings.pick("Invisible", "Görünmez", "Невидимый"),
        PersonaState::Away => strings.pick("Away", "Uzakta", "Отошёл"),
        PersonaState::Busy => strings.pick("Busy", "Meşgul", "Занят"),
    }
}

fn append_tag(title: &mut String, tag: &str) {
    if !title.is_empty() && !title.ends_with(' ') {
        title.push(' ');
    }
    title.push_str(tag);
}

fn accent(ui: &egui::Ui) -> Color32 {
    ui.visuals().selection.bg_fill
}

fn muted(ui: &egui::Ui) -> Color32 {
    let color = ui
        .visuals()
        .override_text_color
        .unwrap_or_else(|| ui.visuals().text_color());
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 165)
}

/// Human friendly duration. Under one hour shows minutes so a freshly started
/// account does not look stuck at "0.0 hours".
fn format_hours(hours: f64, strings: &Strings) -> String {
    if !hours.is_finite() || hours <= 0.0 {
        return "0 min".to_string();
    }
    if hours < 1.0 {
        return format!("{} min", (hours * 60.0).round().max(1.0) as u32);
    }
    format!("{hours:.1} {}", strings.hours_unit)
}

fn short_hours(hours: f64) -> String {
    if !hours.is_finite() || hours <= 0.0 {
        return "0m".to_string();
    }
    if hours < 1.0 {
        format!("{}m", (hours * 60.0).round().max(1.0) as u32)
    } else {
        format!("{hours:.1}h")
    }
}

fn push_log(log: &Arc<Mutex<Vec<String>>>, line: impl Into<String>) {
    if let Ok(mut log) = log.lock() {
        log.push(line.into());
        if log.len() > 200 {
            log.remove(0);
        }
    }
}

/// Maps the worker's internal status strings to the selected UI language.
fn localize_status(strings: &Strings, status: &str) -> String {
    let lower = status.to_lowercase();
    if lower.contains("boosting") {
        return status.replace("boosting", strings.pick("boosting", "aktif", "активен"));
    }
    if lower.contains("durduruldu") {
        return strings
            .pick("Stopped", "Durduruldu", "Остановлено")
            .to_string();
    }
    if lower.contains("durdu") {
        return strings.pick("Stopped", "Durdu", "Остановлен").to_string();
    }
    if lower.contains("hata") || lower.contains("error") {
        return strings.pick("Error", "Hata", "Ошибка").to_string();
    }
    if lower.contains("bağlan") || lower.contains("connect") {
        return strings
            .pick("Connecting", "Bağlanıyor", "Подключение")
            .to_string();
    }
    status.to_string()
}

fn status_color(ui: &egui::Ui, status: &str) -> Color32 {
    let lower = status.to_lowercase();
    if lower.contains("hata")
        || lower.contains("error")
        || lower.contains("durduruldu")
        || lower.contains("stopped")
    {
        theme::danger(ui)
    } else if lower.contains("boosting") || lower.contains("kasılıyor") || lower.contains("кач")
    {
        theme::success(ui)
    } else {
        theme::warning(ui)
    }
}

fn pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(Color32::from_rgba_unmultiplied(
            color.r(),
            color.g(),
            color.b(),
            30,
        ))
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 90),
        ))
        .rounding(10.0)
        .inner_margin(egui::Margin::symmetric(8.0, 3.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).color(color));
        });
}

struct Chip<'a> {
    icon: Icon,
    text: &'a str,
    color: Color32,
}

impl egui::Widget for Chip<'_> {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let text_color = ui.visuals().text_color();
        let text_galley = ui.fonts(|fonts| {
            fonts.layout_no_wrap(
                self.text.to_owned(),
                egui::FontId::proportional(10.5),
                text_color,
            )
        });

        let icon_size = 12.0;
        let gap = 5.0;
        let padding = egui::vec2(7.0, 3.0);
        let size = egui::vec2(
            icon_size + gap + text_galley.size().x,
            icon_size.max(text_galley.size().y),
        ) + padding * 2.0;
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());

        ui.painter().rect_filled(
            rect,
            8.0,
            Color32::from_rgba_unmultiplied(self.color.r(), self.color.g(), self.color.b(), 26),
        );
        let icon_rect = Rect::from_center_size(
            egui::pos2(rect.left() + padding.x + icon_size / 2.0, rect.center().y),
            Vec2::splat(icon_size),
        );
        icons::paint(ui, self.icon, icon_rect, self.color);
        ui.painter().galley(
            egui::pos2(
                icon_rect.right() + gap,
                rect.center().y - text_galley.size().y / 2.0,
            ),
            text_galley,
            text_color,
        );
        response
    }
}

fn action_button(ui: &mut egui::Ui, label: &str, color: Color32) -> bool {
    ui.add(
        egui::Button::new(RichText::new(label).size(11.0).color(color))
            .min_size(Vec2::new(0.0, 30.0)),
    )
    .clicked()
}

fn section(
    ui: &mut egui::Ui,
    id: &str,
    icon_kind: Icon,
    title: &str,
    default_open: bool,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let fill = theme::card_fill(ui.ctx());
    let stroke = Stroke::new(1.0_f32, ui.visuals().widgets.noninteractive.bg_stroke.color);
    let state_id = egui::Id::new(("supboost.section", id));
    egui::Frame::none()
        .fill(fill)
        .stroke(stroke)
        .rounding(12.0)
        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());

            let mut open = ui
                .data(|data| data.get_temp::<bool>(state_id))
                .unwrap_or(default_open);
            let label = ui.horizontal_wrapped(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
                let center = rect.center();
                let arrow = if open {
                    vec![
                        egui::pos2(center.x - 4.0, center.y - 2.0),
                        egui::pos2(center.x + 4.0, center.y - 2.0),
                        egui::pos2(center.x, center.y + 3.0),
                    ]
                } else {
                    vec![
                        egui::pos2(center.x - 2.0, center.y - 4.0),
                        egui::pos2(center.x + 3.0, center.y),
                        egui::pos2(center.x - 2.0, center.y + 4.0),
                    ]
                };
                ui.painter().add(egui::Shape::convex_polygon(
                    arrow,
                    ui.visuals().strong_text_color(),
                    Stroke::NONE,
                ));
                let (icon_rect, _) =
                    ui.allocate_exact_size(Vec2::splat(15.0), egui::Sense::hover());
                icons::paint(ui, icon_kind, icon_rect, ui.visuals().strong_text_color());
                ui.add(
                    egui::Label::new(RichText::new(title.to_owned()).size(13.5).strong()).wrap(),
                );
            });

            // The whole header row is tappable, not just the glyphs.
            let hit = egui::Rect::from_min_max(
                egui::pos2(ui.max_rect().left(), label.response.rect.top() - 2.0),
                egui::pos2(ui.max_rect().right(), label.response.rect.bottom() + 2.0),
            );
            let response = ui
                .interact(hit, state_id.with("header"), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() {
                open = !open;
                ui.data_mut(|data| data.insert_temp(state_id, open));
            }

            if open {
                ui.add_space(4.0);
                add_contents(ui);
            }
        });
    ui.add_space(8.0);
}

fn stat_card(
    ui: &mut egui::Ui,
    width: f32,
    icon_kind: Icon,
    value: &str,
    label: &str,
    color: Color32,
) {
    egui::Frame::none()
        .fill(theme::card_fill(ui.ctx()))
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 70),
        ))
        .rounding(10.0)
        .inner_margin(egui::Margin::symmetric(9.0, 7.0))
        .show(ui, |ui| {
            ui.set_min_width((width - 18.0).max(48.0));
            ui.vertical(|ui| {
                icons::icon(ui, icon_kind, 13.0, color);
                ui.label(RichText::new(value).size(17.0).strong().color(color));
                ui.label(RichText::new(label).size(8.5).color(muted(ui)));
            });
        });
}

fn guess_log_level(line: &str) -> &'static str {
    let lower = line.to_lowercase();
    if lower.contains("error") || lower.contains("hata") || lower.contains("ошибка") {
        "ERROR"
    } else if lower.contains("warn") || lower.contains("uyar") || lower.contains("предупр") {
        "WARN"
    } else if lower.contains("success")
        || lower.contains("başar")
        || lower.contains("успех")
        || lower.contains("✓")
    {
        "SUCCESS"
    } else {
        "INFO"
    }
}

fn log_level_color(ui: &egui::Ui, level: &str) -> Color32 {
    if level.eq_ignore_ascii_case("ERROR") {
        theme::danger(ui)
    } else if level.eq_ignore_ascii_case("WARN") {
        theme::warning(ui)
    } else if level.eq_ignore_ascii_case("SUCCESS") {
        theme::success(ui)
    } else {
        muted(ui)
    }
}

fn account_card(ui: &mut egui::Ui, account: &crate::AccountRow, strings: &Strings) -> bool {
    let color = status_color(ui, &account.status);
    let inner = egui::Frame::none()
        .fill(theme::card_fill(ui.ctx()))
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 80),
        ))
        .rounding(10.0)
        .inner_margin(egui::Margin::same(10.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 12.0, color);
                let initial = account
                    .username
                    .chars()
                    .next()
                    .map(|ch| ch.to_uppercase().to_string())
                    .unwrap_or_else(|| "?".to_string());
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    initial,
                    egui::FontId::proportional(13.0),
                    Color32::WHITE,
                );
                ui.label(RichText::new(&account.username).strong().size(13.5));
                ui.label(
                    RichText::new(localize_status(strings, &account.status))
                        .size(11.0)
                        .color(color),
                );
                icons::icon(ui, Icon::ChevronRight, 14.0, muted(ui));
            });
            ui.horizontal_wrapped(|ui| {
                icons::label_inline(
                    ui,
                    Icon::Clock,
                    &format_hours(account.hours_boosted, strings),
                    11.0,
                    muted(ui),
                );
                if let Some(total) = account.total_items {
                    icons::label_inline(ui, Icon::Box, &total.to_string(), 11.0, muted(ui));
                }
                if let Some(cards) = account.card_count {
                    icons::label_inline(ui, Icon::Card, &cards.to_string(), 11.0, muted(ui));
                }
                if let Some(cs2) = account.cs2_items {
                    ui.label(
                        RichText::new(format!("CS2 {cs2}"))
                            .size(11.0)
                            .color(muted(ui)),
                    );
                }
                if let Some(tf2) = account.tf2_items {
                    ui.label(
                        RichText::new(format!("TF2 {tf2}"))
                            .size(11.0)
                            .color(muted(ui)),
                    );
                }
            });
            if account.vac_banned || account.trade_banned || account.limited_account {
                ui.horizontal_wrapped(|ui| {
                    if account.vac_banned {
                        pill(ui, "VAC ban", theme::danger(ui));
                    }
                    if account.trade_banned {
                        pill(ui, "Trade ban", theme::danger(ui));
                    }
                    if account.limited_account {
                        pill(
                            ui,
                            strings.pick("Limited", "Sınırlı", "Ограничен"),
                            theme::warning(ui),
                        );
                    }
                });
            } else if account.health_last_checked.is_some() {
                ui.horizontal_wrapped(|ui| {
                    icons::label_inline(
                        ui,
                        Icon::Shield,
                        strings.pick("Healthy", "Sağlıklı", "Здоров"),
                        10.0,
                        theme::success(ui),
                    );
                });
            }
        });

    let response = ui
        .interact(
            inner.response.rect,
            egui::Id::new(("supboost.account_card", account.id)),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.clicked()
}

fn color_row(ui: &mut egui::Ui, label: &str, color: &mut [u8; 3]) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(label).size(11.0));
        if egui::color_picker::color_edit_button_srgb(ui, color).changed() {
            changed = true;
        }
        ui.label(
            RichText::new(format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2]))
                .size(10.5)
                .color(muted(ui)),
        );
    });
    changed
}

fn set_theme_mode(settings: &mut AppSettings, mode: ThemeMode) {
    settings.theme_mode = mode;
    match mode {
        ThemeMode::Dark => {
            if theme::luminance(settings.custom_colors.text) < 70 {
                settings.custom_colors.text = [198, 212, 223];
                settings.custom_colors.surface = [22, 26, 36];
            }
        }
        ThemeMode::Light => {
            settings.custom_colors.text = [16, 20, 26];
            if theme::luminance(settings.custom_colors.surface) < 160 {
                settings.custom_colors.surface = [245, 247, 250];
            }
        }
        ThemeMode::HyperGlass => {
            // HyperGlass is desktop-only; resolve it to the dark theme.
            settings.theme_mode = ThemeMode::Dark;
            if theme::luminance(settings.custom_colors.text) < 70 {
                settings.custom_colors.text = [225, 235, 245];
                settings.custom_colors.surface = [18, 22, 32];
            }
        }
        ThemeMode::System => {}
    }
}

fn apply_preset(settings: &mut AppSettings, preset: Preset) {
    match preset {
        Preset::Nord => {
            settings.custom_colors = CustomThemeColors {
                surface: [46, 52, 64],
                text: [216, 222, 233],
                accent: [136, 192, 208],
                ..settings.custom_colors.clone()
            };
            settings.theme_mode = ThemeMode::Dark;
        }
        Preset::Dracula => {
            settings.custom_colors = CustomThemeColors {
                surface: [40, 42, 54],
                text: [248, 248, 242],
                accent: [189, 147, 249],
                ..settings.custom_colors.clone()
            };
            settings.theme_mode = ThemeMode::Dark;
        }
        Preset::Solarized => {
            settings.custom_colors = CustomThemeColors {
                surface: [7, 54, 66],
                text: [238, 232, 213],
                accent: [42, 161, 152],
                ..settings.custom_colors.clone()
            };
            settings.theme_mode = ThemeMode::Dark;
        }
        Preset::Default => {
            settings.custom_colors = CustomThemeColors::dark_default();
            settings.theme_mode = ThemeMode::Dark;
        }
    }
}
