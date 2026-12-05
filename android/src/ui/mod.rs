#![allow(dead_code)]

//! Phone dashboard: a compressed, responsive version of the desktop UI.
//!
//! Design rules for the small screen:
//! - every row uses `horizontal_wrapped`, so nothing is pushed off-screen;
//! - cards are collapsible to a single header row;
//! - the bottom bar switches between Dashboard / Drops / Inventory / Trade /
//!   Settings, and the settings page keeps the desktop theme editor.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText, Stroke, Vec2};
use supbooster_core::data::{
    AppSettings, CustomThemeColors, GameEntry, InventoryItem, PersonaState, ThemeMode,
};
use supbooster_core::i18n::{get_strings, Language, Strings};

use crate::ServiceController;

mod theme;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum InventoryFilter {
    All,
    Cards,
    Marketable,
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
    dirty: bool,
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
    selected_account: Option<u64>,
    detail_draft: Option<AccountDraft>,
    detail_search: String,
    inventory_account: Option<u64>,
    inventory_search: String,
    inventory_game: Option<String>,
    inventory_filter: InventoryFilter,
    inventory_sort: InventorySort,
    store_search: String,
    store_results: Arc<Mutex<Vec<(u32, String)>>>,
    store_searching: Arc<AtomicBool>,
    manual_appid: String,
    manual_name: String,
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
            selected_account: None,
            detail_draft: None,
            detail_search: String::new(),
            inventory_account: None,
            inventory_search: String::new(),
            inventory_game: None,
            inventory_filter: InventoryFilter::All,
            inventory_sort: InventorySort::GameAsc,
            store_search: String::new(),
            store_results: Arc::new(Mutex::new(Vec::new())),
            store_searching: Arc::new(AtomicBool::new(false)),
            manual_appid: String::new(),
            manual_name: String::new(),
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
            dirty: false,
        });
        self.detail_search.clear();
        self.store_search.clear();
        self.manual_appid.clear();
        self.manual_name.clear();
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
        if let Some(id) = self.selected_account {
            self.account_detail_tab(ui, strings, id);
            return;
        }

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
                    if account_card(ui, account, strings) {
                        self.open_account(account.id);
                    }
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

        section(ui, "detail_summary", "👤", &detail.username, true, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "⏱ {:.1} {}",
                        detail.hours_boosted, strings.hours_unit
                    ))
                    .size(11.0),
                );
                ui.label(
                    RichText::new(format!("SteamID {}", detail.steam_id))
                        .size(10.5)
                        .color(muted(ui)),
                );
            });
        });

        section(
            ui,
            "detail_presence",
            "✏️",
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
            "detail_games",
            "🎮",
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
                    ui.label(RichText::new("🔎").size(12.0));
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
                    match crate::save_account_presence(
                        draft.id,
                        draft.custom_title.trim().to_string(),
                        draft.persona_state,
                        draft.games.clone(),
                    ) {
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
        let busy = crate::busy_state();
        let currency = self.settings.display_currency;

        let page_title = strings.pick("Inventory", "Envanter", "Инвентарь");
        ui.label(RichText::new(page_title).size(20.0).strong());
        ui.add_space(4.0);

        if accounts.is_empty() {
            section(ui, "inventory", "▣", page_title, true, |ui| {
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
            "▣",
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
                        ui.label(
                            RichText::new(format!("≈ {}", currency.format_usd(total_value)))
                                .size(10.5)
                                .color(theme::success(ui)),
                        );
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
                    ui.horizontal_wrapped(|ui| {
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
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("{} · #{}", item.game_name, item.app_id))
                                .size(9.5)
                                .color(muted(ui)),
                        );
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
                    });
                }
            },
        );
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
                    .id_salt(("supboost_scroll", self.tab, self.selected_account))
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
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 5.0, color);
                ui.label(RichText::new(&account.username).strong().size(13.5));
                ui.label(
                    RichText::new(localize_status(strings, &account.status))
                        .size(11.0)
                        .color(color),
                );
                ui.label(RichText::new("›").size(15.0).color(muted(ui)));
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
