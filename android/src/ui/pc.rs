//! Phone -> PC remote control tab ("PC Connection").
//!
//! The phone is the client here: it connects to the desktop SupBoost server,
//! pairs with a code and then mirrors the desktop's status, accounts, settings
//! and logs and drives the same actions the desktop UI exposes.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use egui::{Color32, RichText};
use serde_json::{json, Map, Value};

use crate::remote_client::{self, PcClient, PcCommand, PcError, PcEvent, PcServer, ServerInfo};
use supbooster_core::i18n::{Language, Strings};

use super::icons::{self, Icon};

const GOOD: Color32 = Color32::from_rgb(90, 210, 140);
const BAD: Color32 = Color32::from_rgb(240, 105, 100);
const WARN: Color32 = Color32::from_rgb(240, 190, 80);
const MUTED: Color32 = Color32::from_rgb(150, 160, 175);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Status,
    Accounts,
    Settings,
    Logs,
    Actions,
}

pub struct PcView {
    client: Option<PcClient>,
    servers: Vec<PcServer>,

    host: String,
    port: String,
    pair_code: String,
    probe_fingerprint: Option<String>,
    probing: bool,
    connecting: bool,

    connected: bool,
    server_info: ServerInfo,
    scopes: Vec<String>,
    fingerprint: Option<String>,
    token: Option<String>,
    settings_rev: u64,

    status: Option<Value>,
    accounts: Vec<Value>,
    logs: Vec<Value>,
    schema: Option<Value>,
    settings_values: Map<String, Value>,
    settings_edit: Map<String, Value>,
    field_buffers: HashMap<String, String>,
    settings_dirty: bool,

    notice: Option<(bool, String)>,
    section: Section,
    action_account: Option<u64>,
    pending_confirm: Option<(String, String, Value)>,
    last_refresh: Instant,
    awaiting_trade_url: bool,
    guard_code: String,
    add_open: bool,
    add_username: String,
    add_password: String,
    add_secret: String,
    add_title: String,
}

impl PcView {
    pub fn new() -> Self {
        let servers = remote_client::load_servers();
        let (host, port) = servers
            .first()
            .map(|server| (server.host.clone(), server.port.to_string()))
            .unwrap_or_else(|| (String::new(), remote_client::DEFAULT_PORT.to_string()));
        Self {
            client: None,
            servers,
            host,
            port,
            pair_code: String::new(),
            probe_fingerprint: None,
            probing: false,
            connecting: false,
            connected: false,
            server_info: ServerInfo::default(),
            scopes: Vec::new(),
            fingerprint: None,
            token: None,
            settings_rev: 0,
            status: None,
            accounts: Vec::new(),
            logs: Vec::new(),
            schema: None,
            settings_values: Map::new(),
            settings_edit: Map::new(),
            field_buffers: HashMap::new(),
            settings_dirty: false,
            notice: None,
            section: Section::Status,
            action_account: None,
            pending_confirm: None,
            last_refresh: Instant::now(),
            awaiting_trade_url: false,
            guard_code: String::new(),
            add_open: false,
            add_username: String::new(),
            add_password: String::new(),
            add_secret: String::new(),
            add_title: String::new(),
        }
    }

    pub fn draw(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        if self.client.is_none() {
            self.client = Some(PcClient::spawn(ui.ctx().clone()));
        }
        self.poll();

        if self.connected && self.last_refresh.elapsed() >= Duration::from_secs(3) {
            self.last_refresh = Instant::now();
            self.refresh_status();
        }

        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(strings.pick("PC Connection", "PC Bağlantısı", "Подключение к ПК"))
                    .font(egui::FontId::proportional(18.0))
                    .strong(),
            );
            if self.connected {
                ui.label(
                    RichText::new(format!(
                        "{} | {}",
                        self.server_info.name, self.server_info.version
                    ))
                    .font(egui::FontId::proportional(11.0))
                    .color(GOOD),
                );
            }
        });
        ui.add_space(4.0);

        if let Some((ok, message)) = &self.notice {
            ui.label(
                RichText::new(message)
                    .font(egui::FontId::proportional(11.0))
                    .color(if *ok { GOOD } else { BAD }),
            );
        }

        if let Some((label, _, _)) = &self.pending_confirm {
            let label = label.clone();
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("! {label}"))
                        .font(egui::FontId::proportional(11.5))
                        .color(WARN),
                );
                if ui
                    .button(strings.pick("Confirm", "Onayla", "Подтвердить"))
                    .clicked()
                {
                    if let Some((_, method, mut params)) = self.pending_confirm.take() {
                        if let Some(object) = params.as_object_mut() {
                            object.insert("confirm".to_string(), Value::Bool(true));
                        }
                        self.send(&method, params);
                    }
                }
                if ui
                    .button(strings.pick("Cancel", "İptal", "Отмена"))
                    .clicked()
                {
                    self.pending_confirm = None;
                }
            });
            ui.add_space(4.0);
        }

        if self.connected {
            self.draw_connected(ui, strings);
        } else {
            self.draw_connect(ui, strings);
        }
    }

    // ── connection ───────────────────────────────────────────────────────────

    fn draw_connect(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        if !self.servers.is_empty() {
            ui.label(
                RichText::new(strings.pick("Paired PCs", "Eşleşmiş PC'ler", "Сопряжённые ПК"))
                    .font(egui::FontId::proportional(13.0))
                    .strong(),
            );
            let servers = self.servers.clone();
            let mut connect: Option<PcServer> = None;
            let mut forget: Option<String> = None;
            for server in &servers {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("{} — {}:{}", server.name, server.host, server.port))
                            .font(egui::FontId::proportional(11.5)),
                    );
                    if ui
                        .button(strings.pick("Connect", "Bağlan", "Подключиться"))
                        .clicked()
                    {
                        connect = Some(server.clone());
                    }
                    if ui
                        .small_button(strings.pick("Forget", "Unut", "Забыть"))
                        .clicked()
                    {
                        forget = Some(server.id.clone());
                    }
                });
            }
            if let Some(server) = connect {
                self.host = server.host.clone();
                self.port = server.port.to_string();
                self.fingerprint = Some(server.fingerprint.clone());
                self.token = Some(server.token.clone());
                self.send_connect(
                    Some(server.fingerprint.clone()),
                    Some(server.token.clone()),
                    None,
                );
            }
            if let Some(id) = forget {
                self.servers.retain(|server| server.id != id);
                let _ = remote_client::save_servers(&self.servers);
            }
            ui.add_space(8.0);
        }

        ui.label(
            RichText::new(strings.pick("Pair a new PC", "Yeni PC eşleştir", "Сопрячь новый ПК"))
                .font(egui::FontId::proportional(13.0))
                .strong(),
        );
        ui.label(
            RichText::new(strings.pick(
                "On the PC open Settings > PC Connection, enable it and read the six-digit code.",
                "PC'de Ayarlar > PC Bağlantısı bölümünü aç, etkinleştir ve altı haneli kodu oku.",
                "На ПК откройте Настройки > Подключение к ПК, включите и прочитайте шестизначный код.",
            ))
            .font(egui::FontId::proportional(11.0))
            .color(MUTED),
        );
        ui.add_space(4.0);

        egui::Grid::new("pc_pair_grid")
            .num_columns(2)
            .spacing([8.0, 6.0])
            .min_col_width(92.0)
            .show(ui, |ui| {
                ui.label(strings.pick("Address", "Adres", "Адрес"));
                ui.text_edit_singleline(&mut self.host);
                ui.end_row();
                ui.label(strings.pick("Port", "Port", "Порт"));
                ui.text_edit_singleline(&mut self.port);
                ui.end_row();
                ui.label(strings.pick("Pairing code", "Eşleştirme kodu", "Код"));
                ui.text_edit_singleline(&mut self.pair_code);
                ui.end_row();
            });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(strings.pick(
                    "Probe certificate",
                    "Sertifikayı sorgula",
                    "Проверить сертификат",
                ))
                .clicked()
            {
                if let Ok(port) = self.port.trim().parse::<u16>() {
                    self.probing = true;
                    self.probe_fingerprint = None;
                    self.notice = None;
                    self.send_cmd(PcCommand::Probe {
                        host: self.host.trim().to_string(),
                        port,
                    });
                } else {
                    self.notice = Some((
                        false,
                        strings
                            .pick("Invalid port", "Geçersiz port", "Неверный порт")
                            .to_string(),
                    ));
                }
            }
            if self.probing {
                ui.label(
                    RichText::new(strings.pick("Probing…", "Sorgulanıyor…", "Проверка…"))
                        .font(egui::FontId::proportional(11.0))
                        .color(WARN),
                );
            }
        });

        if let Some(fingerprint) = self.probe_fingerprint.clone() {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("TLS: {}", format_fingerprint(&fingerprint)))
                    .font(egui::FontId::monospace(10.0))
                    .color(MUTED),
            );
            ui.label(
                RichText::new(strings.pick(
                    "Compare this fingerprint with the PC screen, then pair.",
                    "Bu parmak izini PC ekranıyla karşılaştır, sonra eşleştir.",
                    "Сравните отпечаток с экраном ПК, затем сопрягите.",
                ))
                .font(egui::FontId::proportional(10.5))
                .color(MUTED),
            );
            if ui
                .button(strings.pick("Pair this PC", "Bu PC'yi eşleştir", "Сопрячь этот ПК"))
                .clicked()
            {
                let code = self.pair_code.trim().to_string();
                if code.is_empty() {
                    self.notice = Some((
                        false,
                        strings
                            .pick("Enter the code", "Kodu gir", "Введите код")
                            .to_string(),
                    ));
                } else {
                    self.send_connect(Some(fingerprint.clone()), None, Some(code));
                }
            }
        }

        if self.connecting {
            ui.add_space(4.0);
            ui.label(
                RichText::new(strings.pick("Connecting…", "Bağlanıyor…", "Подключение…"))
                    .font(egui::FontId::proportional(11.0))
                    .color(WARN),
            );
        }
    }

    fn draw_connected(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let fingerprint = self
            .fingerprint
            .as_ref()
            .map(|value| format_fingerprint(value))
            .unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            if let Some(fingerprint) = self.fingerprint.clone() {
                ui.label(
                    RichText::new(format!("TLS {}", format_fingerprint(&fingerprint)))
                        .font(egui::FontId::monospace(9.5))
                        .color(MUTED),
                );
            }
            let _ = fingerprint;
            if ui
                .button(strings.pick("Disconnect", "Bağlantıyı kes", "Отключиться"))
                .clicked()
            {
                self.send_cmd(PcCommand::Disconnect);
            }
        });
        ui.add_space(4.0);

        ui.horizontal_wrapped(|ui| {
            for (section, label) in [
                (Section::Status, strings.pick("Status", "Durum", "Статус")),
                (
                    Section::Accounts,
                    strings.pick("Accounts", "Hesaplar", "Аккаунты"),
                ),
                (
                    Section::Settings,
                    strings.pick("Settings", "Ayarlar", "Настройки"),
                ),
                (Section::Logs, strings.pick("Logs", "Loglar", "Логи")),
                (
                    Section::Actions,
                    strings.pick("Actions", "Aksiyonlar", "Действия"),
                ),
            ] {
                if ui
                    .selectable_label(self.section == section, label)
                    .clicked()
                {
                    self.section = section;
                    if section == Section::Logs {
                        self.send("logs.tail", json!({"limit": 200}));
                    }
                    if section == Section::Settings && self.schema.is_none() {
                        self.send("settings.schema", json!({}));
                        self.send("settings.get", json!({}));
                    }
                }
            }
        });
        ui.add_space(6.0);

        match self.section {
            Section::Status => self.draw_status(ui, strings),
            Section::Accounts => self.draw_accounts(ui, strings),
            Section::Settings => self.draw_settings(ui, strings),
            Section::Logs => self.draw_logs(ui, strings),
            Section::Actions => self.draw_actions(ui, strings),
        }
    }

    fn draw_status(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let Some(status) = self.status.clone() else {
            ui.label(strings.pick("Loading…", "Yükleniyor…", "Загрузка…"));
            return;
        };
        ui.horizontal_wrapped(|ui| {
            for (key, label, color) in [
                (
                    "boosting",
                    strings.pick("boosting", "boosting", "бустинг"),
                    GOOD,
                ),
                (
                    "connecting",
                    strings.pick("connecting", "bağlanıyor", "подключение"),
                    WARN,
                ),
                (
                    "paused",
                    strings.pick("paused", "duraklatıldı", "пауза"),
                    WARN,
                ),
                (
                    "reconnecting",
                    strings.pick("reconnecting", "yeniden bağlanıyor", "переподключение"),
                    WARN,
                ),
                ("guard", strings.pick("guard", "guard", "guard"), WARN),
                ("errors", strings.pick("errors", "hata", "ошибки"), BAD),
                ("idle", strings.pick("idle", "boşta", "простой"), MUTED),
            ] {
                if let Some(value) = status.get(key).and_then(Value::as_u64) {
                    ui.label(
                        RichText::new(format!("{label}: {value}"))
                            .font(egui::FontId::proportional(11.5))
                            .color(if value > 0 { color } else { MUTED }),
                    );
                }
            }
        });
        if let Some(total) = status.get("total").and_then(Value::as_u64) {
            ui.label(
                RichText::new(format!(
                    "{}: {total}",
                    strings.pick("total accounts", "toplam hesap", "всего аккаунтов")
                ))
                .font(egui::FontId::proportional(11.5))
                .color(MUTED),
            );
        }
    }

    fn draw_accounts(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        if ui
            .button(strings.pick("Refresh", "Yenile", "Обновить"))
            .clicked()
        {
            self.send("accounts.list", json!({}));
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(strings.pick("Import from PC", "PC'den içe aktar", "Импортировать с ПК"))
                .clicked()
            {
                self.pending_confirm = Some((
                    strings
                        .pick(
                            "Copy the PC's Steam accounts (session tokens) to this phone? Passwords are not copied.",
                            "PC'deki Steam hesapları (oturum anahtarları) bu telefona kopyalansın mı? Şifreler kopyalanmaz.",
                            "Скопировать аккаунты Steam (ключи сессий) с ПК на этот телефон? Пароли не копируются.",
                        )
                        .to_string(),
                    "accounts.transfer".to_string(),
                    json!({}),
                ));
            }
            if ui
                .button(strings.pick("Export to PC", "PC'ye aktar", "Экспортировать на ПК"))
                .clicked()
            {
                let transfer = crate::service::accounts_transfer(None);
                let accounts = transfer
                    .get("accounts")
                    .cloned()
                    .unwrap_or_else(|| json!([]));
                self.pending_confirm = Some((
                    strings
                        .pick(
                            "Copy this phone's Steam accounts (session tokens) to the PC? Passwords are never sent.",
                            "Bu telefondaki Steam hesapları (oturum anahtarları) PC'ye kopyalansın mı? Şifreler asla gönderilmez.",
                            "Скопировать аккаунты Steam (токены сессии) с этого телефона на ПК? Пароли не отправляются.",
                        )
                        .to_string(),
                    "accounts.import".to_string(),
                    json!({"accounts": accounts}),
                ));
            }
            ui.label(
                RichText::new(strings.pick(
                    "Uses the PC's saved Steam session, so no password is needed.",
                    "PC'de kayıtlı Steam oturumunu kullanır, şifre gerekmez.",
                    "Использует сохранённую сессию Steam на ПК, пароль не нужен.",
                ))
                .font(egui::FontId::proportional(10.0))
                .color(MUTED),
            );
        });
        ui.add_space(4.0);
        let accounts = self.accounts.clone();
        if accounts.is_empty() {
            ui.label(
                RichText::new(strings.pick(
                    "No accounts reported by the PC.",
                    "PC'den hesap gelmedi.",
                    "ПК не вернул аккаунты.",
                ))
                .font(egui::FontId::proportional(11.0))
                .color(MUTED),
            );
        }
        let mut guard_id: Option<u64> = None;
        for account in &accounts {
            let id = account.get("id").and_then(Value::as_u64).unwrap_or(0);
            let username = account
                .get("username")
                .and_then(Value::as_str)
                .unwrap_or("?");
            let status = account.get("status").and_then(Value::as_str).unwrap_or("?");
            let status_lower = status.to_lowercase();
            if status_lower.contains("guard") && guard_id.is_none() {
                guard_id = Some(id);
            }
            let hours = account
                .get("hours_boosted")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let color = if status_lower.contains("boost") {
                GOOD
            } else if status_lower.contains("error") {
                BAD
            } else {
                MUTED
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("{username}  |  {status}  |  {hours:.1}h"))
                        .font(egui::FontId::proportional(11.5))
                        .color(color),
                );
                if icon_button(ui, Icon::Play, "Start", GOOD) {
                    self.send("accounts.action", json!({"id": id, "action": "start"}));
                }
                if icon_button(ui, Icon::Stop, "Stop", WARN) {
                    self.send("accounts.action", json!({"id": id, "action": "stop"}));
                }
                if icon_button(ui, Icon::Restart, "Restart", GOOD) {
                    self.send("accounts.action", json!({"id": id, "action": "restart"}));
                }
                if icon_button(ui, Icon::Shield, "VAC / trade ban", WARN) {
                    self.send("accounts.health", json!({"id": id}));
                }
                if icon_button(ui, Icon::Chart, "Steam library", MUTED) {
                    self.send("accounts.refresh_games", json!({"id": id}));
                }
                if icon_button(ui, Icon::Box, "Inventory", MUTED) {
                    self.send("accounts.refresh_inventory", json!({"id": id}));
                }
                if icon_button(ui, Icon::Link, "Trade URL", MUTED) {
                    self.send("trade.request_url", json!({"id": id}));
                }
                if icon_button(ui, Icon::Trash, "Delete", BAD) {
                    self.pending_confirm = Some((
                        format!(
                            "{} {}",
                            strings.pick("Delete account", "Hesabı sil", "Удалить аккаунт"),
                            username
                        ),
                        "accounts.delete".to_string(),
                        json!({"id": id}),
                    ));
                }
            });
        }

        if let Some(id) = guard_id {
            ui.add_space(6.0);
            ui.label(
                RichText::new(strings.pick(
                    "Steam Guard code needed",
                    "Steam Guard kodu gerekli",
                    "Нужен код Steam Guard",
                ))
                .font(egui::FontId::proportional(11.5))
                .color(WARN),
            );
            ui.horizontal_wrapped(|ui| {
                ui.text_edit_singleline(&mut self.guard_code);
                if ui
                    .button(strings.pick("Submit", "Gönder", "Отправить"))
                    .clicked()
                {
                    let code = self.guard_code.trim().to_string();
                    if !code.is_empty() {
                        self.send("accounts.guard", json!({"id": id, "code": code}));
                        self.guard_code.clear();
                    }
                }
            });
        }

        ui.add_space(8.0);
        if ui
            .button(strings.pick("+ Add account", "+ Hesap ekle", "+ Добавить аккаунт"))
            .clicked()
        {
            self.add_open = !self.add_open;
        }
        if self.add_open {
            egui::Grid::new("pc_add_account")
                .num_columns(2)
                .spacing([8.0, 5.0])
                .min_col_width(92.0)
                .show(ui, |ui| {
                    ui.label(strings.pick("Username", "Kullanıcı adı", "Логин"));
                    ui.text_edit_singleline(&mut self.add_username);
                    ui.end_row();
                    ui.label(strings.pick("Password", "Şifre", "Пароль"));
                    ui.add(egui::TextEdit::singleline(&mut self.add_password).password(true));
                    ui.end_row();
                    ui.label(strings.pick("Shared secret", "Shared secret", "Shared secret"));
                    ui.add(egui::TextEdit::singleline(&mut self.add_secret).password(true));
                    ui.end_row();
                    ui.label(strings.pick("Custom title", "Özel başlık", "Заголовок"));
                    ui.text_edit_singleline(&mut self.add_title);
                    ui.end_row();
                });
            if ui
                .button(strings.pick("Add to PC", "PC'ye ekle", "Добавить на ПК"))
                .clicked()
            {
                let username = self.add_username.trim().to_string();
                if username.is_empty() {
                    self.notice = Some((
                        false,
                        strings
                            .pick(
                                "Username is required",
                                "Kullanıcı adı gerekli",
                                "Введите логин",
                            )
                            .to_string(),
                    ));
                } else {
                    let mut entry = json!({
                        "username": username,
                        "password": self.add_password.clone(),
                    });
                    if !self.add_secret.trim().is_empty() {
                        entry["shared_secret"] = json!(self.add_secret.trim());
                    }
                    if !self.add_title.trim().is_empty() {
                        entry["custom_title"] = json!(self.add_title.trim());
                    }
                    self.send(
                        "accounts.add",
                        json!({"merge": "skip", "accounts": [entry]}),
                    );
                    self.add_username.clear();
                    self.add_password.clear();
                    self.add_secret.clear();
                    self.add_title.clear();
                    self.add_open = false;
                }
            }
        }
    }

    fn draw_settings(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let Some(schema) = self.schema.clone() else {
            ui.label(strings.pick(
                "Loading settings…",
                "Ayarlar yükleniyor…",
                "Загрузка настроек…",
            ));
            self.send("settings.schema", json!({}));
            self.send("settings.get", json!({}));
            return;
        };
        let groups = schema
            .get("groups")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for group in groups {
            let title = group
                .get("title")
                .map(|value| pick_label(value, strings))
                .unwrap_or("Group");
            let fields = group
                .get("fields")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            egui::CollapsingHeader::new(title)
                .default_open(false)
                .show(ui, |ui| {
                    for field in fields {
                        self.draw_field(ui, &field, strings);
                    }
                });
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(strings.pick("Save settings", "Ayarları kaydet", "Сохранить"))
                .clicked()
            {
                let values = Value::Object(self.settings_edit.clone());
                self.send(
                    "settings.put",
                    json!({"rev": self.settings_rev, "values": values}),
                );
            }
            if ui
                .button(strings.pick("Reload", "Yeniden yükle", "Перезагрузить"))
                .clicked()
            {
                self.send("settings.get", json!({}));
            }
            if self.settings_dirty {
                ui.label(
                    RichText::new("*")
                        .color(WARN)
                        .font(egui::FontId::proportional(10.0)),
                );
            }
        });
    }

    fn draw_field(&mut self, ui: &mut egui::Ui, field: &Value, strings: &Strings) {
        let key = field.get("key").and_then(Value::as_str).unwrap_or("");
        if key.is_empty() {
            return;
        }
        let label = field
            .get("label")
            .map(|value| pick_label(value, strings))
            .filter(|value| !value.is_empty())
            .unwrap_or(key);
        let kind = field.get("kind").and_then(Value::as_str).unwrap_or("text");
        let secret = field
            .get("secret")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let min = field.get("min").and_then(Value::as_f64);
        let max = field.get("max").and_then(Value::as_f64);
        let options = field
            .get("options")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        match kind {
            "bool" => {
                let mut value = self
                    .settings_edit
                    .get(key)
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if ui
                    .checkbox(
                        &mut value,
                        RichText::new(label).font(egui::FontId::proportional(11.5)),
                    )
                    .changed()
                {
                    self.settings_edit
                        .insert(key.to_string(), Value::Bool(value));
                    self.settings_dirty = true;
                }
            }
            "int" => {
                let mut value = self
                    .settings_edit
                    .get(key)
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(label).font(egui::FontId::proportional(11.0)));
                    let mut drag = egui::DragValue::new(&mut value).speed(1.0);
                    if let (Some(min), Some(max)) = (min, max) {
                        drag = drag.range(min..=max);
                    }
                    if ui.add(drag).changed() {
                        self.settings_edit.insert(key.to_string(), json!(value));
                        self.settings_dirty = true;
                    }
                });
            }
            "float" => {
                let mut value = self
                    .settings_edit
                    .get(key)
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(label).font(egui::FontId::proportional(11.0)));
                    let mut drag = egui::DragValue::new(&mut value).speed(0.01);
                    if let (Some(min), Some(max)) = (min, max) {
                        drag = drag.range(min..=max);
                    }
                    if ui.add(drag).changed() {
                        self.settings_edit.insert(key.to_string(), json!(value));
                        self.settings_dirty = true;
                    }
                });
            }
            "enum" => {
                let current = self
                    .settings_edit
                    .get(key)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(label).font(egui::FontId::proportional(11.0)));
                    egui::ComboBox::from_id_salt(("pc_enum", key))
                        .selected_text(current.clone())
                        .show_ui(ui, |ui| {
                            for option in &options {
                                let value = option
                                    .get("value")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string();
                                let text = option
                                    .get("label")
                                    .map(|label| pick_label(label, strings))
                                    .filter(|label| !label.is_empty())
                                    .unwrap_or(&value)
                                    .to_string();
                                if ui.selectable_label(current == value, text).clicked() {
                                    self.settings_edit
                                        .insert(key.to_string(), Value::String(value));
                                    self.settings_dirty = true;
                                }
                            }
                        });
                });
            }
            "string_list" => {
                let mut buffer = self.field_buffers.get(key).cloned().unwrap_or_else(|| {
                    self.settings_edit
                        .get(key)
                        .and_then(Value::as_array)
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join("\n")
                        })
                        .unwrap_or_default()
                });
                ui.label(RichText::new(label).font(egui::FontId::proportional(11.0)));
                if ui
                    .add(
                        egui::TextEdit::multiline(&mut buffer)
                            .desired_rows(3)
                            .font(egui::TextStyle::Monospace),
                    )
                    .changed()
                {
                    self.field_buffers.insert(key.to_string(), buffer.clone());
                    let items: Vec<Value> = buffer
                        .lines()
                        .map(str::trim)
                        .filter(|line| !line.is_empty())
                        .map(|line| Value::String(line.to_string()))
                        .collect();
                    self.settings_edit
                        .insert(key.to_string(), Value::Array(items));
                    self.settings_dirty = true;
                }
            }
            "object" => {
                // Nested values (custom colours) are edited on the PC itself.
                if let Some(value) = self.settings_values.get(key) {
                    ui.label(
                        RichText::new(format!("{label}: {}", compact_json(value)))
                            .font(egui::FontId::monospace(9.5))
                            .color(MUTED),
                    );
                }
            }
            _ => {
                let mut buffer = self.field_buffers.get(key).cloned().unwrap_or_else(|| {
                    self.settings_edit
                        .get(key)
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string()
                });
                ui.label(RichText::new(label).font(egui::FontId::proportional(11.0)));
                let edit = egui::TextEdit::singleline(&mut buffer);
                let edit = if secret { edit.password(true) } else { edit };
                if ui.add(edit).changed() {
                    self.field_buffers.insert(key.to_string(), buffer.clone());
                    self.settings_edit
                        .insert(key.to_string(), Value::String(buffer));
                    self.settings_dirty = true;
                }
            }
        }
    }

    fn draw_logs(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        if ui
            .button(strings.pick("Refresh", "Yenile", "Обновить"))
            .clicked()
        {
            self.send("logs.tail", json!({"limit": 200}));
        }
        ui.add_space(3.0);
        let mut text = String::new();
        for line in &self.logs {
            let level = line.get("level").and_then(Value::as_str).unwrap_or("");
            let message = line.get("message").and_then(Value::as_str).unwrap_or("");
            text.push_str(level);
            text.push(' ');
            text.push_str(message);
            text.push('\n');
        }
        egui::ScrollArea::vertical()
            .id_salt("pc_logs")
            .max_height(360.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(text)
                            .font(egui::FontId::monospace(9.5))
                            .color(MUTED),
                    )
                    .wrap(),
                );
            });
    }

    fn draw_actions(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(strings.pick("Scan drops", "Drop tara", "Сканировать дропы"))
                .clicked()
            {
                self.send("drops.scan", json!({}));
            }
            if ui
                .button(strings.pick(
                    "Refresh inventories",
                    "Envanterleri yenile",
                    "Обновить инвентари",
                ))
                .clicked()
            {
                self.send("inventory.refresh", json!({}));
            }
            if ui
                .button(strings.pick(
                    "Claim free games",
                    "Ücretsiz oyunları al",
                    "Получить бесплатные игры",
                ))
                .clicked()
            {
                self.send("free_games.claim", json!({}));
            }
        });
        ui.add_space(6.0);

        let accounts = self.accounts.clone();
        if accounts.is_empty() {
            ui.label(
                RichText::new(strings.pick(
                    "Connect and load accounts first.",
                    "Önce hesapları yükle.",
                    "Сначала загрузите аккаунты.",
                ))
                .font(egui::FontId::proportional(11.0))
                .color(MUTED),
            );
            return;
        }
        let current = accounts
            .iter()
            .find(|account| {
                Some(account.get("id").and_then(Value::as_u64).unwrap_or(0)) == self.action_account
            })
            .and_then(|account| account.get("username").and_then(Value::as_str))
            .unwrap_or("")
            .to_string();
        egui::ComboBox::from_id_salt("pc_action_account")
            .selected_text(if current.is_empty() {
                strings
                    .pick("Select account", "Hesap seç", "Выберите аккаунт")
                    .to_string()
            } else {
                current
            })
            .show_ui(ui, |ui| {
                for account in &accounts {
                    let id = account.get("id").and_then(Value::as_u64).unwrap_or(0);
                    let username = account
                        .get("username")
                        .and_then(Value::as_str)
                        .unwrap_or("?");
                    if ui
                        .selectable_label(self.action_account == Some(id), username)
                        .clicked()
                    {
                        self.action_account = Some(id);
                    }
                }
            });
        let Some(id) = self.action_account else {
            return;
        };
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(strings.pick(
                    "Load market listings",
                    "Pazar listelerini yükle",
                    "Загрузить лоты",
                ))
                .clicked()
            {
                self.send("market.load", json!({"id": id}));
            }
            if ui
                .button(strings.pick("Market listings", "Pazar listeleri", "Лоты"))
                .clicked()
            {
                self.send("market.listings", json!({}));
            }
            if ui
                .button(strings.pick("Trade URL", "Takas URL'si", "Ссылка обмена"))
                .clicked()
            {
                self.send("trade.request_url", json!({"id": id}));
            }
            if ui
                .button(strings.pick("Accept gifts", "Hediyeleri kabul et", "Принять подарки"))
                .clicked()
            {
                self.send("trade.accept_gifts", json!({"id": id}));
            }
            if ui
                .button(strings.pick("Full discovery", "Keşfi tamamla", "Очередь открытий"))
                .clicked()
            {
                self.send("discovery.complete", json!({"id": id}));
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(strings.pick(
                    "Sell duplicate cards",
                    "Kopya kartları sat",
                    "Продать дубликаты",
                ))
                .clicked()
            {
                self.pending_confirm = Some((
                    strings
                        .pick(
                            "Sell duplicate cards",
                            "Kopya kartları sat",
                            "Продать дубликаты",
                        )
                        .to_string(),
                    "inventory.sell_duplicates".to_string(),
                    json!({"id": id}),
                ));
            }
            if ui
                .button(strings.pick(
                    "Smart auto-sell",
                    "Akıllı otomatik satış",
                    "Умная распродажа",
                ))
                .clicked()
            {
                self.send("inventory.smart_auto_sell", json!({"id": id}));
            }
        });
    }

    // ── events ───────────────────────────────────────────────────────────────

    fn poll(&mut self) {
        let Some(client) = &self.client else {
            return;
        };
        for event in client.poll() {
            match event {
                PcEvent::ProbeOk { fingerprint } => {
                    self.probing = false;
                    self.probe_fingerprint = Some(fingerprint);
                }
                PcEvent::ConnectStarted { .. } => {
                    self.connecting = true;
                    self.notice = None;
                }
                PcEvent::Connected {
                    fingerprint,
                    token,
                    server,
                    scopes,
                    settings_rev,
                    ..
                } => {
                    self.connecting = false;
                    self.connected = true;
                    self.fingerprint = Some(fingerprint.clone());
                    self.token = token.clone();
                    self.server_info = server.clone();
                    self.scopes = scopes;
                    self.settings_rev = settings_rev.unwrap_or(0);
                    self.notice = Some((true, format!("Connected to {}", server.name)));
                    self.remember_server(&fingerprint, token);
                    self.refresh_status();
                    self.send("settings.schema", json!({}));
                    self.send("settings.get", json!({}));
                    self.send("logs.tail", json!({"limit": 200}));
                }
                PcEvent::Disconnected { reason } => {
                    self.connected = false;
                    self.status = None;
                    self.notice = Some((false, reason));
                }
                PcEvent::Response { method, result } => self.handle_response(&method, result),
                PcEvent::Failed { method, error } => {
                    if method == "probe" {
                        self.probing = false;
                    }
                    if method == "connect" {
                        self.connecting = false;
                        if error.is("auth") {
                            // The PC no longer knows this token (app data reset or
                            // device revoked). Drop it so the next attempt pairs.
                            let host = self.host.trim().to_string();
                            let port = self
                                .port
                                .trim()
                                .parse::<u16>()
                                .unwrap_or(remote_client::DEFAULT_PORT);
                            for server in &mut self.servers {
                                if server.host == host && server.port == port {
                                    server.token.clear();
                                }
                            }
                            let _ = remote_client::save_servers(&self.servers);
                        }
                    }
                    if method == "settings.put" && error.is("conflict") {
                        // Someone changed the settings on the PC itself; reload.
                        self.settings_dirty = false;
                        self.send("settings.get", json!({}));
                        self.notice = Some((
                            false,
                            "Settings changed on the PC; reloaded. Edit and save again."
                                .to_string(),
                        ));
                    } else {
                        self.notice = Some((false, describe_error(&error)));
                    }
                }
                PcEvent::Info(message) => {
                    self.notice = Some((false, message));
                }
            }
        }
    }

    fn handle_response(&mut self, method: &str, result: Value) {
        match method {
            "status.get" => {
                self.status = Some(result.clone());
                if let Some(rev) = result.get("settings_rev").and_then(Value::as_u64) {
                    if rev != self.settings_rev && !self.settings_dirty {
                        self.settings_rev = rev;
                        self.send("settings.get", json!({}));
                    }
                }
            }
            "accounts.list" => {
                self.accounts = result
                    .get("accounts")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
            }
            "accounts.transfer" => {
                let entries = result
                    .get("accounts")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let (imported, updated, skipped) =
                    crate::service::import_pc_accounts(&entries);
                let message = match supbooster_core::data::get_global_settings().language {
                    Language::Turkish => format!(
                        "Aktarım tamam: {imported} yeni, {updated} güncellendi, {skipped} atlandı."
                    ),
                    Language::Russian => format!(
                        "Перенос готов: {imported} новых, {updated} обновлено, {skipped} пропущено."
                    ),
                    Language::English => format!(
                        "Transfer complete: {imported} new, {updated} updated, {skipped} skipped."
                    ),
                };
                self.notice = Some((true, message));
                self.refresh_status();
            }
            "accounts.import" => {
                let imported = result.get("imported").and_then(Value::as_u64).unwrap_or(0);
                let updated = result.get("updated").and_then(Value::as_u64).unwrap_or(0);
                let skipped = result.get("skipped").and_then(Value::as_u64).unwrap_or(0);
                let errors = result
                    .get("errors")
                    .and_then(Value::as_array)
                    .map(|list| list.len())
                    .unwrap_or(0);
                let message = match supbooster_core::data::get_global_settings().language {
                    Language::Turkish => format!(
                        "PC'ye aktarım: {imported} yeni, {updated} güncellendi, {skipped} atlandı, {errors} hata."
                    ),
                    Language::Russian => format!(
                        "Экспорт на ПК: {imported} новых, {updated} обновлено, {skipped} пропущено, {errors} ошибок."
                    ),
                    Language::English => format!(
                        "Exported to PC: {imported} new, {updated} updated, {skipped} skipped, {errors} errors."
                    ),
                };
                self.notice = Some((errors == 0, message));
                self.send("accounts.list", json!({}));
                self.refresh_status();
            }
            "settings.schema" => {
                self.schema = Some(result);
            }
            "settings.get" => {
                self.settings_values = result
                    .get("values")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                self.settings_edit = self.settings_values.clone();
                self.field_buffers.clear();
                self.settings_dirty = false;
                if let Some(rev) = result.get("rev").and_then(Value::as_u64) {
                    self.settings_rev = rev;
                }
            }
            "settings.put" => {
                self.settings_dirty = false;
                if let Some(rev) = result.get("rev").and_then(Value::as_u64) {
                    self.settings_rev = rev;
                }
                self.notice = Some((true, "Settings saved".to_string()));
                self.send("settings.get", json!({}));
            }
            "logs.tail" => {
                self.logs = result
                    .get("lines")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
            }
            "accounts.action"
            | "accounts.add"
            | "accounts.update"
            | "accounts.delete"
            | "accounts.health"
            | "accounts.refresh_games"
            | "accounts.refresh_inventory"
            | "inventory.sell_duplicates"
            | "inventory.smart_auto_sell"
            | "market.load"
            | "market.cancel"
            | "trade.accept_gifts"
            | "free_games.claim"
            | "discovery.complete"
            | "drops.scan"
            | "inventory.refresh" => {
                self.notice = Some((true, format!("OK: {method}")));
                self.refresh_status();
            }
            "trade.request_url" => {
                // The PC starts an async request; poll `trade.url_result` until ready.
                let ready = result
                    .get("ready")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if ready {
                    self.awaiting_trade_url = false;
                    let ok = result.get("ok").and_then(Value::as_bool).unwrap_or(false);
                    let message = result
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    self.notice = Some((ok, message));
                } else {
                    self.awaiting_trade_url = true;
                    self.notice = Some((
                        true,
                        "Trade URL requested; fetching the result…".to_string(),
                    ));
                }
            }
            "trade.url_result" => {
                let ready = result
                    .get("ready")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if ready {
                    self.awaiting_trade_url = false;
                    let ok = result.get("ok").and_then(Value::as_bool).unwrap_or(false);
                    let message = result
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    self.notice = Some((ok, message));
                }
            }
            "market.listings" => {
                let count = result
                    .get("listings")
                    .and_then(Value::as_array)
                    .map(|items| items.len())
                    .unwrap_or(0);
                let message = result
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                self.notice = Some((
                    message.is_none(),
                    message.unwrap_or_else(|| format!("{count} listing(s)")),
                ));
            }
            other => {
                self.notice = Some((true, format!("OK: {other}")));
            }
        }
    }

    fn remember_server(&mut self, fingerprint: &str, token: Option<String>) {
        let Some(token) = token else {
            return;
        };
        let id = if self.server_info.device_id.is_empty() {
            format!("pc-{}", &fingerprint[..8.min(fingerprint.len())])
        } else {
            self.server_info.device_id.clone()
        };
        let name = if self.server_info.name.is_empty() {
            self.host.clone()
        } else {
            self.server_info.name.clone()
        };
        let port = self
            .port
            .trim()
            .parse::<u16>()
            .unwrap_or(remote_client::DEFAULT_PORT);
        let entry = PcServer {
            id: id.clone(),
            name,
            host: self.host.trim().to_string(),
            port,
            fingerprint: fingerprint.to_string(),
            token,
            last_seen: Some(remote_client::now_label()),
            auto_connect: false,
        };
        if let Some(existing) = self.servers.iter_mut().find(|server| server.id == id) {
            *existing = entry;
        } else {
            self.servers.push(entry);
        }
        let _ = remote_client::save_servers(&self.servers);
    }

    fn refresh_status(&mut self) {
        self.send("status.get", json!({}));
        self.send("accounts.list", json!({}));
        if self.awaiting_trade_url {
            self.send("trade.url_result", json!({}));
        }
    }

    fn send(&self, method: &str, params: Value) {
        if let Some(client) = &self.client {
            client.send(PcCommand::Request {
                method: method.to_string(),
                params,
            });
        }
    }

    fn send_cmd(&self, command: PcCommand) {
        if let Some(client) = &self.client {
            client.send(command);
        }
    }

    fn send_connect(
        &mut self,
        fingerprint: Option<String>,
        token: Option<String>,
        pair_code: Option<String>,
    ) {
        let Ok(port) = self.port.trim().parse::<u16>() else {
            self.notice = Some((false, "Invalid port".to_string()));
            return;
        };
        self.connecting = true;
        self.notice = None;
        self.send_cmd(PcCommand::Connect {
            tag: 1,
            host: self.host.trim().to_string(),
            port,
            fingerprint,
            token,
            pair_code,
            client_name: remote_client::default_client_name(),
        });
    }
}

fn describe_error(error: &PcError) -> String {
    match error.code.as_str() {
        "pairing_required" => "Pairing required: enter the code shown on the PC.".to_string(),
        "bad_code" => "Wrong or expired pairing code.".to_string(),
        "pairing_locked" => "Too many wrong codes. Try again in a few minutes.".to_string(),
        "fingerprint" => "Certificate fingerprint mismatch (possible MITM).".to_string(),
        _ => format!("{}: {}", error.code, error.message),
    }
}

fn format_fingerprint(fingerprint: &str) -> String {
    let normalized = remote_client::normalize_fingerprint(fingerprint);
    normalized
        .as_bytes()
        .chunks(4)
        .map(|chunk| std::str::from_utf8(chunk).unwrap_or_default())
        .collect::<Vec<_>>()
        .join(" ")
}

fn compact_json(value: &Value) -> String {
    let text = serde_json::to_string(value).unwrap_or_default();
    if text.chars().count() > 90 {
        let mut shortened: String = text.chars().take(90).collect();
        shortened.push('…');
        shortened
    } else {
        text
    }
}

/// Picks a localized label object (`{en, tr, ru}`) for the current language.
fn pick_label<'a>(value: &'a Value, strings: &Strings) -> &'a str {
    let key = match strings.lang {
        supbooster_core::i18n::Language::Turkish => "tr",
        supbooster_core::i18n::Language::Russian => "ru",
        _ => "en",
    };
    value
        .get(key)
        .and_then(Value::as_str)
        .or_else(|| value.get("en").and_then(Value::as_str))
        .unwrap_or("")
}

/// Compact clickable vector icon used for the per-account action row.
fn icon_button(ui: &mut egui::Ui, kind: Icon, tip: &str, color: Color32) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(
            rect,
            4.0,
            Color32::from_rgba_unmultiplied(255, 255, 255, 20),
        );
    }
    let tint = if response.hovered() {
        Color32::WHITE
    } else {
        color
    };
    icons::paint(ui, kind, rect.shrink(5.0), tint);
    response.on_hover_text(tip).clicked()
}
