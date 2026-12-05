//! Notification bridge.
//!
//! The Linux build shells out to `notify-send`/`zenity`; Android has no such
//! programs. Android installs a sink (see `android/src/notify.rs`) that forwards
//! these events to the Java `NotificationManager`, so drops and errors show up
//! as real system notifications even while the app is in the background.
//!
//! Every event is also mirrored into the app log, which keeps the desktop build
//! and the debug log useful without a platform sink.

use crate::i18n::Language;
use std::sync::{Mutex, OnceLock};

/// Severity/type of a local notification. The Android side uses it for the
/// notification category; other platforms can ignore it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationKind {
    Drop,
    Error,
    Status,
    Info,
}

impl NotificationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Drop => "drop",
            Self::Error => "error",
            Self::Status => "status",
            Self::Info => "info",
        }
    }
}

type Sink = Box<dyn Fn(NotificationKind, &str, &str) + Send + Sync + 'static>;

fn sink_slot() -> &'static Mutex<Option<Sink>> {
    static SINK: OnceLock<Mutex<Option<Sink>>> = OnceLock::new();
    SINK.get_or_init(|| Mutex::new(None))
}

/// Installs (or clears) the platform notification sink.
pub fn set_sink(sink: Option<Sink>) {
    if let Ok(mut lock) = sink_slot().lock() {
        *lock = sink;
    }
}

fn has_sink() -> bool {
    sink_slot()
        .lock()
        .map(|lock| lock.is_some())
        .unwrap_or(false)
}

fn emit(kind: NotificationKind, title: &str, message: &str) {
    crate::logger::log_info(&format!("[notification] {title}: {message}"));
    if let Ok(lock) = sink_slot().lock() {
        if let Some(sink) = lock.as_ref() {
            sink(kind, title, message);
        }
    }
}

/// Generic info notification (previous behaviour: log-only).
pub fn show_toast(title: &str, message: &str) {
    emit(NotificationKind::Info, title, message);
}

fn language() -> Language {
    crate::data::get_global_settings().language
}

/// Notifies about a newly dropped trading card. Honours the
/// `mobile_notify_drops` setting and reports account, game, card and price.
pub fn notify_card_drop(account: &str, game: &str, card: &str, price: &str) {
    let settings = crate::data::get_global_settings();
    if !settings.mobile_notify_drops {
        return;
    }
    let (title, body) = match language() {
        Language::Turkish => (
            format!("Kart düştü · {game}"),
            format!("Hesap: {account}\nKart: {card}\nFiyat: {price}"),
        ),
        Language::Russian => (
            format!("Выпала карточка · {game}"),
            format!("Аккаунт: {account}\nКарточка: {card}\nЦена: {price}"),
        ),
        Language::English => (
            format!("Card dropped · {game}"),
            format!("Account: {account}\nCard: {card}\nPrice: {price}"),
        ),
    };
    emit(NotificationKind::Drop, &title, &body);
}

/// Notifies about a login/boost error for one account. Honours
/// `mobile_notify_errors`.
pub fn notify_error(account: &str, error: &str) {
    if !crate::data::get_global_settings().mobile_notify_errors {
        return;
    }
    let title = match language() {
        Language::Turkish => format!("Hata · {account}"),
        Language::Russian => format!("Ошибка · {account}"),
        Language::English => format!("Error · {account}"),
    };
    emit(NotificationKind::Error, &title, error);
}

/// Notifies about an account state change (started/stopped/reconnecting).
/// Honours `mobile_notify_status`; off by default because it is chatty.
pub fn notify_status(account: &str, status: &str) {
    if !crate::data::get_global_settings().mobile_notify_status {
        return;
    }
    let title = match language() {
        Language::Turkish => format!("Durum · {account}"),
        Language::Russian => format!("Состояние · {account}"),
        Language::English => format!("Status · {account}"),
    };
    emit(NotificationKind::Status, &title, status);
}

/// Whether a platform sink is installed (used by the Android test button).
pub fn sink_ready() -> bool {
    has_sink()
}
