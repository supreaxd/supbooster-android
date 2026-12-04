#![allow(dead_code)]

//! Phone dashboard: a compressed, responsive version of the desktop UI.
//!
//! Design rules for the small screen:
//! - every row uses `horizontal_wrapped`, so nothing is pushed off-screen;
//! - cards are collapsible to a single header row;
//! - the bottom bar switches between Dashboard / Drops / Inventory / Trade /
//!   Settings, and the settings page keeps the desktop theme editor.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText, Stroke, Vec2};
use supbooster_core::data::{AppSettings, CustomThemeColors, ThemeMode};
use supbooster_core::i18n::{get_strings, Language, Strings};

use crate::ServiceController;

mod theme;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Dashboard,
    Drops,
    Inventory,
    Trade,
    Settings,
}

#[derive(Clone, Copy)]
enum Preset {
    Nord,
    Dracula,
    Solarized,
    Default,
}

#[derive(Clone, Copy)]
enum Action {
    Start,
    Stop,
    Restart,
    Import,
    RefreshInventory,
    ScanDrops,
    Battery,
    ProbeCm,
    ProbeHttps,
    ClearLog,
}

type ThemeSignature = (ThemeMode, [u8; 3], [u8; 3], [u8; 3], bool);

pub struct App {
    controller: Option<ServiceController>,
    tab: Tab,
    settings: AppSettings,
    settings_dirty: bool,
    settings_dirty_at: Option<Instant>,
    base_pixels_per_point: f32,
    last_theme: Option<ThemeSignature>,
    probe_text: String,
    log: Arc<Mutex<Vec<String>>>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, controller: Option<ServiceController>) -> Self {
        let settings = crate::load_settings();
        theme::apply(&cc.egui_ctx, settings.theme_mode, &settings.custom_colors);
        let initial_log = get_strings(settings.language)
            .pick(
                "Ready. Service status refreshes every second.",
                "Hazır. Servis durumu her saniye yenilenir.",
                "Готово. Статус сервиса обновляется каждую секунду.",
            )
            .to_string();

        Self {
            controller,
            tab: Tab::Dashboard,
            settings,
            settings_dirty: false,
            settings_dirty_at: None,
            base_pixels_per_point: 0.0,
            last_theme: None,
            probe_text: String::new(),
            log: Arc::new(Mutex::new(vec![initial_log])),
        }
    }

    fn mark_dirty(&mut self) {
        self.settings_dirty = true;
        self.settings_dirty_at = Some(Instant::now());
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
            if action_button(ui, strings.btn_start, theme::success(ui)) {
                self.run_action(Action::Start, ui.ctx());
            }
            if action_button(ui, strings.btn_stop, theme::danger(ui)) {
                self.run_action(Action::Stop, ui.ctx());
            }
            if action_button(ui, strings.btn_restart, accent) {
                self.run_action(Action::Restart, ui.ctx());
            }
            if action_button(ui, strings.pick("Import", "İçe aktar", "Импорт"), accent) {
                self.run_action(Action::Import, ui.ctx());
            }
        });
    }

    fn bottom_nav(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let accent = accent(ui);
        let entries = [
            (
                Tab::Dashboard,
                "■",
                strings.pick("Panel", "Panel", "Панель"),
            ),
            (Tab::Drops, "♦", strings.pick("Drops", "Drop", "Дропы")),
            (
                Tab::Inventory,
                "▣",
                strings.pick("Items", "Envanter", "Инвент."),
            ),
            (Tab::Trade, "⚖", strings.pick("Trade", "Ticaret", "Трейд")),
            (
                Tab::Settings,
                "⚙",
                strings.pick("Settings", "Ayarlar", "Настройки"),
            ),
        ];

        ui.spacing_mut().item_spacing.x = 2.0;
        let spacing = ui.spacing().item_spacing.x;
        // Never force a minimum width: five 48pt buttons would overflow the
        // panel at high UI scales and push the last tab off-screen.
        let width = ((ui.available_width() - spacing * 4.0) / 5.0).max(1.0);
        // Keep the nav text at a constant physical size so the labels do not
        // clip when the rest of the UI is zoomed in.
        let scale = (ui.ctx().pixels_per_point() / self.base_pixels_per_point.max(0.1)).max(0.1);
        let font_size = (10.5 / scale).clamp(7.0, 13.0);
        ui.horizontal(|ui| {
            for (tab, icon, label) in entries {
                let selected = self.tab == tab;
                let text = RichText::new(format!("{icon}\n{label}"))
                    .size(font_size)
                    .color(if selected { accent } else { muted(ui) });
                let fill = if selected {
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 34)
                } else {
                    Color32::TRANSPARENT
                };
                let response = ui.add_sized(
                    [width, 46.0],
                    egui::Button::new(text)
                        .frame(false)
                        .fill(fill)
                        .rounding(10.0),
                );
                if response.clicked() {
                    self.tab = tab;
                }
            }
        });

        // Keep the navigation row above the Android system navigation bar.
        // The NativeActivity is fullscreen, but the system still owns the
        // bottom 48dp for gestures / three-button navigation.
        ui.add_space(48.0 / scale);
    }

    fn dashboard_tab(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let status = crate::service_status();
        let accounts = crate::account_views();
        let accent = accent(ui);
        let color = status_color(ui, &status);
        let mut action: Option<Action> = None;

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
            .rounding(14.0)
            .inner_margin(egui::Margin::same(12.0))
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
                ui.label(
                    RichText::new(localize_status(strings, &status))
                        .size(20.0)
                        .strong()
                        .color(color),
                );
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

        ui.add_space(8.0);
        let accounts_text = format!("{} {}", accounts.len(), strings.accounts_title);
        let hours_text = format!("{total_hours:.1} {}", strings.hours_unit);
        let items_text = format!("{total_items} {}", strings.pick("items", "eşya", "предм."));
        let cards_text = format!("{total_cards} {}", strings.pick("cards", "kart", "карт"));
        ui.horizontal_wrapped(|ui| {
            ui.add(Chip {
                icon: "👥",
                text: &accounts_text,
                color: accent,
            });
            ui.add(Chip {
                icon: "⏱",
                text: &hours_text,
                color: theme::success(ui),
            });
            ui.add(Chip {
                icon: "▣",
                text: &items_text,
                color: theme::warning(ui),
            });
            ui.add(Chip {
                icon: "♦",
                text: &cards_text,
                color: theme::danger(ui),
            });
        });

        ui.add_space(8.0);
        section(ui, "accounts", "👥", strings.accounts_title, true, |ui| {
            if accounts.is_empty() {
                ui.label(RichText::new(strings.no_accounts).strong());
                ui.label(
                    RichText::new(strings.no_accounts_hint)
                        .size(11.0)
                        .color(muted(ui)),
                );
            } else {
                for account in &accounts {
                    account_card(ui, account, strings);
                    ui.add_space(6.0);
                }
            }
        });

        section(
            ui,
            "diagnostics",
            "🛠",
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

    fn drops_tab(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let accounts = crate::account_views();
        let busy = crate::busy_state().drops;
        let mut action: Option<Action> = None;

        ui.label(
            RichText::new(strings.active_drops_title)
                .size(20.0)
                .strong(),
        );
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
            if busy {
                ui.spinner();
            }
        });

        ui.add_space(8.0);
        section(ui, "drops", "♦", strings.active_drops_title, true, |ui| {
            if accounts.is_empty() {
                ui.label(RichText::new(strings.no_accounts).strong());
                ui.label(
                    RichText::new(strings.no_accounts_hint)
                        .size(11.0)
                        .color(muted(ui)),
                );
            }
            for account in &accounts {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&account.username).strong());
                    if let Some(cards) = account.card_count {
                        ui.label(
                            RichText::new(format!(
                                "· {cards} {}",
                                strings.pick("cards", "kart", "карт")
                            ))
                            .size(10.5)
                            .color(muted(ui)),
                        );
                    }
                });

                let drops = crate::active_drops(account.steam_id);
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
                    for drop in drops {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&drop.name).size(12.0));
                            ui.label(
                                RichText::new(format!(
                                    "{} {}",
                                    drop.remaining_cards, strings.badge_cards_left
                                ))
                                .size(10.5)
                                .color(theme::warning(ui)),
                            );
                        });
                    }
                }
                ui.add_space(6.0);
            }
        });

        if let Some(action) = action {
            self.run_action(action, ui.ctx());
        }
    }

    fn inventory_tab(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let accounts = crate::account_views();
        let busy = crate::busy_state().inventory;
        let mut action: Option<Action> = None;

        ui.label(RichText::new(strings.inventory_title).size(20.0).strong());
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let label = if busy {
                strings.pick("Refreshing...", "Yenileniyor...", "Обновление...")
            } else {
                strings.btn_refresh_inventory
            };
            if ui.add_enabled(!busy, egui::Button::new(label)).clicked() {
                action = Some(Action::RefreshInventory);
            }
            if busy {
                ui.spinner();
            }
        });

        ui.add_space(8.0);
        section(ui, "inventory", "▣", strings.inventory_title, true, |ui| {
            if accounts.is_empty() {
                ui.label(RichText::new(strings.no_accounts).strong());
                ui.label(
                    RichText::new(strings.no_accounts_hint)
                        .size(11.0)
                        .color(muted(ui)),
                );
            }
            for account in &accounts {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&account.username).strong());
                    if let Some(last) = &account.last_checked {
                        ui.label(
                            RichText::new(format!("· {last}"))
                                .size(10.0)
                                .color(muted(ui)),
                        );
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    let total = account.total_items.unwrap_or(0);
                    let cards = account.card_count.unwrap_or(0);
                    let cs2 = account.cs2_items.unwrap_or(0);
                    let tf2 = account.tf2_items.unwrap_or(0);
                    let accent = accent(ui);
                    ui.add(Chip {
                        icon: "▣",
                        text: &total.to_string(),
                        color: theme::warning(ui),
                    });
                    ui.add(Chip {
                        icon: "♦",
                        text: &cards.to_string(),
                        color: theme::danger(ui),
                    });
                    ui.add(Chip {
                        icon: "CS2",
                        text: &cs2.to_string(),
                        color: accent,
                    });
                    ui.add(Chip {
                        icon: "TF2",
                        text: &tf2.to_string(),
                        color: theme::success(ui),
                    });
                });
                ui.add_space(6.0);
            }
        });

        if let Some(action) = action {
            self.run_action(action, ui.ctx());
        }
    }

    fn trade_tab(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let mut changed = false;
        ui.label(RichText::new(strings.tab_trade_balance).size(20.0).strong());
        ui.add_space(4.0);

        section(ui, "trade", "⚖", strings.tab_trade_balance, true, |ui| {
            let response = ui.checkbox(
                &mut self.settings.inventory_tracking,
                strings.opt_inventory_tracking,
            );
            if response.changed() {
                changed = true;
            }

            ui.add_space(4.0);
            ui.label(
                RichText::new(strings.pick(
                    "Auto-claim interval (minutes):",
                    "Otomatik talep aralığı (dakika):",
                    "Интервал авто-получения (минуты):",
                ))
                .size(11.0),
            );
            ui.spacing_mut().slider_width = (ui.available_width() - 70.0).max(90.0);
            let response = ui.add(
                egui::Slider::new(&mut self.settings.auto_claim_interval_mins, 30..=720)
                    .suffix(" min"),
            );
            if response.changed() {
                changed = true;
            }

            ui.add_space(4.0);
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
        });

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
            "🎨",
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
                        (ThemeMode::HyperGlass, "HyperGlass"),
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
            "🌐",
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
            "🔍",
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
            "▦",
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
            "🛡",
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

        if self.base_pixels_per_point <= 0.0 {
            self.base_pixels_per_point = ctx.pixels_per_point().max(0.1);
        }
        let target = self.base_pixels_per_point * self.settings.ui_scale.clamp(0.75, 1.6);
        if (ctx.pixels_per_point() - target).abs() > 0.001 {
            ctx.set_pixels_per_point(target);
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
                    .inner_margin(egui::Margin::symmetric(12.0, 8.0)),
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
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        match self.tab {
                            Tab::Dashboard => self.dashboard_tab(ui, &strings),
                            Tab::Drops => self.drops_tab(ui, &strings),
                            Tab::Inventory => self.inventory_tab(ui, &strings),
                            Tab::Trade => self.trade_tab(ui, &strings),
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
    icon: &'a str,
    text: &'a str,
    color: Color32,
}

impl egui::Widget for Chip<'_> {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let icon_galley = ui.fonts(|fonts| {
            fonts.layout_no_wrap(
                self.icon.to_owned(),
                egui::FontId::proportional(11.0),
                self.color,
            )
        });
        let text_color = ui.visuals().text_color();
        let text_galley = ui.fonts(|fonts| {
            fonts.layout_no_wrap(
                self.text.to_owned(),
                egui::FontId::proportional(10.5),
                text_color,
            )
        });

        let gap = 4.0;
        let padding = egui::vec2(7.0, 3.0);
        let size = egui::vec2(
            icon_galley.size().x + gap + text_galley.size().x,
            icon_galley.size().y.max(text_galley.size().y),
        ) + padding * 2.0;
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());

        ui.painter().rect_filled(
            rect,
            8.0,
            Color32::from_rgba_unmultiplied(self.color.r(), self.color.g(), self.color.b(), 26),
        );
        let center_y = rect.center().y;
        let icon_width = icon_galley.size().x;
        ui.painter().galley(
            egui::pos2(
                rect.left() + padding.x,
                center_y - icon_galley.size().y / 2.0,
            ),
            icon_galley,
            self.color,
        );
        ui.painter().galley(
            egui::pos2(
                rect.left() + padding.x + icon_width + gap,
                center_y - text_galley.size().y / 2.0,
            ),
            text_galley,
            text_color,
        );
        response
    }
}

fn action_button(ui: &mut egui::Ui, label: &str, color: Color32) -> bool {
    ui.add(
        egui::Button::new(RichText::new(label).size(12.0).color(color))
            .min_size(Vec2::new(0.0, 30.0)),
    )
    .clicked()
}

fn section(
    ui: &mut egui::Ui,
    id: &str,
    icon: &str,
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
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("{icon}  {title}"))
                            .size(13.5)
                            .strong(),
                    )
                    .wrap(),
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

fn account_card(ui: &mut egui::Ui, account: &crate::AccountRow, strings: &Strings) {
    let color = status_color(ui, &account.status);
    egui::Frame::none()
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
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 5.0, color);
                ui.label(RichText::new(&account.username).strong().size(13.5));
                ui.label(
                    RichText::new(localize_status(strings, &account.status))
                        .size(11.0)
                        .color(color),
                );
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "⏱ {:.1} {}",
                        account.hours_boosted, strings.hours_unit
                    ))
                    .size(11.0)
                    .color(muted(ui)),
                );
                if let Some(total) = account.total_items {
                    ui.label(RichText::new(format!("▣ {total}")).size(11.0));
                }
                if let Some(cards) = account.card_count {
                    ui.label(RichText::new(format!("♦ {cards}")).size(11.0));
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
        });
}

fn color_row(ui: &mut egui::Ui, label: &str, color: &mut [u8; 3]) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(label).size(11.5));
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
            settings.theme_mode = ThemeMode::HyperGlass;
        }
        Preset::Dracula => {
            settings.custom_colors = CustomThemeColors {
                surface: [40, 42, 54],
                text: [248, 248, 242],
                accent: [189, 147, 249],
                ..settings.custom_colors.clone()
            };
            settings.theme_mode = ThemeMode::HyperGlass;
        }
        Preset::Solarized => {
            settings.custom_colors = CustomThemeColors {
                surface: [7, 54, 66],
                text: [238, 232, 213],
                accent: [42, 161, 152],
                ..settings.custom_colors.clone()
            };
            settings.theme_mode = ThemeMode::HyperGlass;
        }
        Preset::Default => {
            settings.custom_colors = CustomThemeColors::dark_default();
            settings.theme_mode = ThemeMode::Dark;
        }
    }
}
