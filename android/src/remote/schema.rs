//! Builds a UI-agnostic description of `AppSettings` so the PC can render a
//! settings form without sharing Rust types with the phone.

use serde_json::{json, Map, Value};
use supbooster_core::data::AppSettings;

const SECRET_KEYS: &[&str] = &[
    "telegram_bot_token",
    "discord_webhook_url",
    "steam_web_api_key",
    "auto_send_main_trade_url",
];

pub fn is_secret(key: &str) -> bool {
    SECRET_KEYS.contains(&key)
}

/// Replaces secret string values with the protocol placeholder.
pub fn mask_secrets(value: &mut Value) {
    let Some(object) = value.as_object_mut() else {
        return;
    };
    for key in SECRET_KEYS {
        if let Some(slot) = object.get_mut(*key) {
            if slot.is_string() {
                *slot = Value::String("********".to_string());
            }
        }
    }
}

fn humanize(key: &str) -> String {
    let mut out = String::new();
    for (index, part) in key.split('_').filter(|part| !part.is_empty()).enumerate() {
        if index > 0 {
            out.push(' ');
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

fn label_for(key: &str) -> (String, String, String) {
    match key {
        "remote_enabled" => (
            "Remote control".to_string(),
            "Uzaktan yÃ¶netim".to_string(),
            "Ğ£Ğ´Ğ°Ğ»Ñ‘Ğ½Ğ½Ğ¾Ğµ ÑƒĞ¿Ñ€Ğ°Ğ²Ğ»ĞµĞ½Ğ¸Ğµ".to_string(),
        ),
        "remote_port" => ("Port".to_string(), "Port".to_string(), "ĞŸĞ¾Ñ€Ñ‚".to_string()),
        "remote_allow_wan" => (
            "Internet access".to_string(),
            "Ä°nternet Ã¼zerinden eriÅŸim".to_string(),
            "Ğ”Ğ¾ÑÑ‚ÑƒĞ¿ Ñ‡ĞµÑ€ĞµĞ· Ğ¸Ğ½Ñ‚ĞµÑ€Ğ½ĞµÑ‚".to_string(),
        ),
        "remote_confirm_destructive" => (
            "Confirm destructive actions".to_string(),
            "YÄ±kÄ±cÄ± iÅŸlemlerde onay".to_string(),
            "ĞŸĞ¾Ğ´Ñ‚Ğ²ĞµÑ€Ğ¶Ğ´Ğ°Ñ‚ÑŒ Ğ¾Ğ¿Ğ°ÑĞ½Ñ‹Ğµ Ğ´ĞµĞ¹ÑÑ‚Ğ²Ğ¸Ñ".to_string(),
        ),
        "mobile_notify_drops" => (
            "Card drop notifications".to_string(),
            "Kart düşüş bildirimleri".to_string(),
            "Уведомления о карточках".to_string(),
        ),
        "mobile_notify_errors" => (
            "Error notifications".to_string(),
            "Hata bildirimleri".to_string(),
            "Уведомления об ошибках".to_string(),
        ),
        "mobile_notify_status" => (
            "Status notifications".to_string(),
            "Durum bildirimleri".to_string(),
            "Уведомления о состоянии".to_string(),
        ),
        "ui_scale" => (
            "Interface scale".to_string(),
            "ArayÃ¼z Ã¶lÃ§eÄŸi".to_string(),
            "ĞœĞ°ÑÑˆÑ‚Ğ°Ğ± Ğ¸Ğ½Ñ‚ĞµÑ€Ñ„ĞµĞ¹ÑĞ°".to_string(),
        ),
        "theme_mode" => ("Theme".to_string(), "Tema".to_string(), "Ğ¢ĞµĞ¼Ğ°".to_string()),
        "language" => (
            "Language".to_string(),
            "Dil".to_string(),
            "Ğ¯Ğ·Ñ‹Ğº".to_string(),
        ),
        "telegram_bot_token" => (
            "Telegram bot token".to_string(),
            "Telegram bot token".to_string(),
            "Ğ¢Ğ¾ĞºĞµĞ½ Telegram-Ğ±Ğ¾Ñ‚Ğ°".to_string(),
        ),
        "discord_webhook_url" => (
            "Discord webhook".to_string(),
            "Discord webhook".to_string(),
            "Discord webhook".to_string(),
        ),
        "steam_web_api_key" => (
            "Steam Web API key".to_string(),
            "Steam Web API anahtarÄ±".to_string(),
            "ĞšĞ»ÑÑ‡ Steam Web API".to_string(),
        ),
        _ => {
            let label = humanize(key);
            (label.clone(), label.clone(), label)
        }
    }
}

fn group_for(key: &str) -> &'static str {
    if key.starts_with("remote_") {
        return "remote";
    }
    if matches!(
        key,
        "language" | "theme_mode" | "ui_scale" | "custom_colors" | "compact_mode" | "always_on_top"
    ) {
        return "appearance";
    }
    if key.starts_with("telegram_") || key.starts_with("discord_") {
        return "notifications";
    }
    if key.starts_with("mobile_notify_") {
        return "notifications";
    }
    if key.starts_with("scheduler_") || key.starts_with("low_perf_") {
        return "scheduler";
    }
    if key.starts_with("trade_")
        || key.starts_with("auto_sell_")
        || key.starts_with("sell_")
        || key.starts_with("proxy_")
        || key.starts_with("auto_send_")
        || matches!(
            key,
            "whitelist_enabled"
                | "whitelist_market_hash_names"
                | "locked_market_hash_names"
                | "locked_asset_ids"
                | "display_currency"
                | "auto_accept_incoming_gifts"
        )
    {
        return "trading";
    }
    if key.starts_with("card_")
        || key.starts_with("inventory_")
        || key.starts_with("auto_switch_")
        || key.starts_with("auto_claim_")
        || key.starts_with("auto_refresh_")
        || key.starts_with("startup_")
        || matches!(
            key,
            "price_history_enabled" | "account_health_check_enabled" | "disk_monitor_enabled"
        )
    {
        return "drops";
    }
    if key.starts_with("process_")
        || key.starts_with("prevent_")
        || key.starts_with("auto_ram_")
        || key.starts_with("web_app_")
        || matches!(
            key,
            "dev_debug_mode"
                | "auto_check_updates"
                | "github_repo"
                | "export_logs_on_exit"
                | "keyboard_shortcuts_enabled"
        )
    {
        return "system";
    }
    "general"
}

const GROUPS: &[(&str, &str, &str, &str)] = &[
    ("general", "General", "Genel", "ĞĞ±Ñ‰Ğ¸Ğµ"),
    ("appearance", "Appearance", "GÃ¶rÃ¼nÃ¼m", "Ğ’Ğ½ĞµÑˆĞ½Ğ¸Ğ¹ Ğ²Ğ¸Ğ´"),
    (
        "remote",
        "Mobile Connection",
        "Mobil baÄŸlantÄ±",
        "ĞœĞ¾Ğ±Ğ¸Ğ»ÑŒĞ½Ğ¾Ğµ Ğ¿Ğ¾Ğ´ĞºĞ»ÑÑ‡ĞµĞ½Ğ¸Ğµ",
    ),
    (
        "notifications",
        "Notifications",
        "Bildirimler",
        "Ğ£Ğ²ĞµĞ´Ğ¾Ğ¼Ğ»ĞµĞ½Ğ¸Ñ",
    ),
    (
        "drops",
        "Drops & inventory",
        "Drop ve envanter",
        "Ğ”Ñ€Ğ¾Ğ¿ Ğ¸ Ğ¸Ğ½Ğ²ĞµĞ½Ñ‚Ğ°Ñ€ÑŒ",
    ),
    ("trading", "Trading", "Ticaret", "Ğ¢Ğ¾Ñ€Ğ³Ğ¾Ğ²Ğ»Ñ"),
    ("scheduler", "Scheduler", "ZamanlayÄ±cÄ±", "ĞŸĞ»Ğ°Ğ½Ğ¸Ñ€Ğ¾Ğ²Ñ‰Ğ¸Ğº"),
    ("system", "System", "Sistem", "Ğ¡Ğ¸ÑÑ‚ĞµĞ¼Ğ°"),
];

fn enum_options(key: &str) -> Option<Vec<Value>> {
    let options: &[(&str, &str, &str, &str)] = match key {
        "language" => &[
            ("English", "English", "Ä°ngilizce", "ĞĞ½Ğ³Ğ»Ğ¸Ğ¹ÑĞºĞ¸Ğ¹"),
            ("Turkish", "Turkish", "TÃ¼rkÃ§e", "Ğ¢ÑƒÑ€ĞµÑ†ĞºĞ¸Ğ¹"),
            ("Russian", "Russian", "RusÃ§a", "Ğ ÑƒÑÑĞºĞ¸Ğ¹"),
        ],
        "theme_mode" => &[
            ("Dark", "Dark", "Koyu", "Ğ¢Ñ‘Ğ¼Ğ½Ğ°Ñ"),
            ("Light", "Light", "AÃ§Ä±k", "Ğ¡Ğ²ĞµÑ‚Ğ»Ğ°Ñ"),
            ("System", "System", "Sistem", "Ğ¡Ğ¸ÑÑ‚ĞµĞ¼Ğ½Ğ°Ñ"),
            ("HyperGlass", "HyperGlass", "HyperGlass", "HyperGlass"),
        ],
        "sell_strategy" => &[
            ("Undercut", "Undercut", "AltÄ±na kÄ±r", "ĞŸĞ¾Ğ´Ñ€ĞµĞ·Ğ°Ñ‚ÑŒ"),
            ("QuickSell", "Quick sell", "HÄ±zlÄ± sat", "Ğ‘Ñ‹ÑÑ‚Ñ€Ğ°Ñ Ğ¿Ñ€Ğ¾Ğ´Ğ°Ğ¶Ğ°"),
            (
                "MarketPrice",
                "Market price",
                "Pazar fiyatÄ±",
                "Ğ Ñ‹Ğ½Ğ¾Ñ‡Ğ½Ğ°Ñ Ñ†ĞµĞ½Ğ°",
            ),
            ("CustomOffset", "Custom offset", "Ã–zel ofset", "Ğ¡Ğ²Ğ¾Ğ¹ Ğ¾Ñ‚ÑÑ‚ÑƒĞ¿"),
            (
                "HighestBuyOrder",
                "Highest buy order",
                "En yÃ¼ksek alÄ±m",
                "ĞœĞ°ĞºÑ. Ñ†ĞµĞ½Ğ° Ğ¿Ğ¾ĞºÑƒĞ¿ĞºĞ¸",
            ),
        ],
        "display_currency" => &[
            ("Usd", "USD", "USD", "USD"),
            ("Try", "TRY", "TRY", "TRY"),
            ("Eur", "EUR", "EUR", "EUR"),
            ("Rub", "RUB", "RUB", "RUB"),
            ("Gbp", "GBP", "GBP", "GBP"),
        ],
        _ => return None,
    };
    Some(
        options
            .iter()
            .map(|(value, en, tr, ru)| {
                json!({
                    "value": value,
                    "label": {"en": en, "tr": tr, "ru": ru},
                })
            })
            .collect(),
    )
}

fn numeric_bounds(key: &str) -> (Option<f64>, Option<f64>) {
    match key {
        "ui_scale" => (Some(0.8), Some(1.5)),
        "web_app_port" | "remote_port" => (Some(1024.0), Some(65535.0)),
        "scheduler_start_hour"
        | "scheduler_end_hour"
        | "scheduled_consolidate_hour"
        | "scheduled_autosell_hour"
        | "preset_start_hour"
        | "preset_end_hour" => (Some(0.0), Some(23.0)),
        "afk_cooldown_mins" | "auto_claim_interval_mins" => (Some(0.0), Some(1440.0)),
        "trade_chunk_size" => (Some(1.0), Some(255.0)),
        "trade_keep_min_copies" => (Some(1.0), Some(10.0)),
        "auto_sell_threshold" | "sell_custom_offset" => (Some(0.0), Some(10_000.0)),
        _ => (None, None),
    }
}

fn field_value(key: &str, value: &Value) -> Option<Value> {
    let (kind, options) = match value {
        Value::Bool(_) => ("bool", Vec::new()),
        Value::Number(number) => {
            if number.is_f64() && number.as_f64().map(|v| v.fract() != 0.0).unwrap_or(true) {
                ("float", Vec::new())
            } else {
                ("int", Vec::new())
            }
        }
        Value::String(_) => {
            if enum_options(key).is_some() {
                ("enum", enum_options(key).unwrap_or_default())
            } else {
                ("text", Vec::new())
            }
        }
        Value::Array(items) if items.iter().all(|item| item.is_string()) => {
            ("string_list", Vec::new())
        }
        Value::Array(_) | Value::Object(_) => ("object", Vec::new()),
        _ => return None,
    };

    let label = label_for(key);
    let (min, max) = numeric_bounds(key);
    let mut field = Map::new();
    field.insert("key".to_string(), Value::String(key.to_string()));
    field.insert("kind".to_string(), Value::String(kind.to_string()));
    field.insert(
        "label".to_string(),
        json!({"en": label.0, "tr": label.1, "ru": label.2}),
    );
    field.insert("secret".to_string(), Value::Bool(is_secret(key)));
    field.insert("multiline".to_string(), Value::Bool(kind == "object"));
    field.insert("help".to_string(), Value::Null);
    if !options.is_empty() {
        field.insert("options".to_string(), Value::Array(options));
    }
    if let Some(min) = min {
        field.insert("min".to_string(), json!(min));
    }
    if let Some(max) = max {
        field.insert("max".to_string(), json!(max));
    }
    Some(Value::Object(field))
}

pub fn build(settings: &AppSettings) -> Value {
    let snapshot = serde_json::to_value(settings).unwrap_or(Value::Object(Map::new()));
    let object = snapshot.as_object().cloned().unwrap_or_default();

    let mut buckets: Vec<(&'static str, Vec<Value>)> =
        GROUPS.iter().map(|(id, _, _, _)| (*id, Vec::new())).collect();

    for (key, value) in object {
        let Some(field) = field_value(&key, &value) else {
            continue;
        };
        let group = group_for(&key);
        if let Some(bucket) = buckets.iter_mut().find(|(id, _)| *id == group) {
            bucket.1.push(field);
        }
    }

    let groups: Vec<Value> = GROUPS
        .iter()
        .filter_map(|(id, en, tr, ru)| {
            let (_, fields) = buckets.iter().find(|(bucket_id, _)| bucket_id == id)?;
            if fields.is_empty() {
                return None;
            }
            Some(json!({
                "id": id,
                "title": {"en": en, "tr": tr, "ru": ru},
                "fields": fields,
            }))
        })
        .collect();

    json!({ "groups": groups })
}
