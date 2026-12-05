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

fn label_for(key: &str) -> String {
    match key {
        "remote_enabled" => "Uzaktan yönetim".to_string(),
        "remote_port" => "Port".to_string(),
        "remote_allow_wan" => "İnternet üzerinden erişim".to_string(),
        "remote_confirm_destructive" => "Yıkıcı işlemlerde onay".to_string(),
        "ui_scale" => "Arayüz ölçeği".to_string(),
        "theme_mode" => "Tema".to_string(),
        "language" => "Dil".to_string(),
        "telegram_bot_token" => "Telegram bot token".to_string(),
        "discord_webhook_url" => "Discord webhook".to_string(),
        "steam_web_api_key" => "Steam Web API anahtarı".to_string(),
        _ => humanize(key),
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

const GROUPS: &[(&str, &str, &str)] = &[
    ("general", "General", "Genel"),
    ("appearance", "Appearance", "Görünüm"),
    ("remote", "Mobile Connection", "Mobil bağlantı"),
    ("notifications", "Notifications", "Bildirimler"),
    ("drops", "Drops & inventory", "Drop ve envanter"),
    ("trading", "Trading", "Ticaret"),
    ("scheduler", "Scheduler", "Zamanlayıcı"),
    ("system", "System", "Sistem"),
];

fn enum_options(key: &str) -> Option<Vec<Value>> {
    let options: &[(&str, &str, &str)] = match key {
        "language" => &[
            ("English", "English", "İngilizce"),
            ("Turkish", "Turkish", "Türkçe"),
            ("Russian", "Russian", "Rusça"),
        ],
        "theme_mode" => &[
            ("Dark", "Dark", "Koyu"),
            ("Light", "Light", "Açık"),
            ("System", "System", "Sistem"),
        ],
        "sell_strategy" => &[
            ("Undercut", "Undercut", "Altına kır"),
            ("QuickSell", "Quick sell", "Hızlı sat"),
            ("MarketPrice", "Market price", "Pazar fiyatı"),
            ("CustomOffset", "Custom offset", "Özel ofset"),
            ("HighestBuyOrder", "Highest buy order", "En yüksek alım"),
        ],
        "display_currency" => &[
            ("Usd", "USD", "USD"),
            ("Try", "TRY", "TRY"),
            ("Eur", "EUR", "EUR"),
            ("Rub", "RUB", "RUB"),
            ("Gbp", "GBP", "GBP"),
        ],
        _ => return None,
    };
    Some(
        options
            .iter()
            .map(|(value, en, tr)| {
                json!({
                    "value": value,
                    "label": {"en": en, "tr": tr, "ru": en},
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
        json!({"en": label, "tr": label, "ru": label}),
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
        GROUPS.iter().map(|(id, _, _)| (*id, Vec::new())).collect();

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
        .filter_map(|(id, en, tr)| {
            let (_, fields) = buckets.iter().find(|(bucket_id, _)| bucket_id == id)?;
            if fields.is_empty() {
                return None;
            }
            Some(json!({
                "id": id,
                "title": {"en": en, "tr": tr, "ru": en},
                "fields": fields,
            }))
        })
        .collect();

    json!({ "groups": groups })
}
