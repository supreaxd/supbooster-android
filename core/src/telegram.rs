//! Telegram bot stub for the first Android boosting milestone.
//!
//! The full bot is ported later; keeping the runtime-account accessor and the
//! alert hook lets the Steam worker compile without the Telegram dependency.

use std::sync::{Arc, Mutex};

use crate::data::Account;

pub fn get_runtime_accounts() -> Vec<Arc<Mutex<Account>>> {
    Vec::new()
}

pub fn send_telegram_alert(message: &str) {
    crate::logger::log_info(&format!("[Telegram disabled] {message}"));
}
