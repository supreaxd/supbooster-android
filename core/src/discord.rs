/// Discord Webhook bildirimleri.
/// Kart düşüşü, hata ve durum değişikliklerini belirtilen webhook URL'sine gönderir.
/// Bloking (sync) HTTP client kullanıyor çünkü çağrılar sync context'ten yapılıyor.
use crate::data::AccountStatus;

pub struct DiscordNotifier {
    webhook_url: String,
    notify_cards: bool,
    notify_errors: bool,
    notify_status: bool,
}

impl DiscordNotifier {
    pub fn new(
        webhook_url: String,
        notify_cards: bool,
        notify_errors: bool,
        notify_status: bool,
    ) -> Self {
        Self {
            webhook_url,
            notify_cards,
            notify_errors,
            notify_status,
        }
    }

    /// Kart düşüşü bildirimi gönderir
    pub fn notify_card_drop(&self, username: &str, game_name: &str, card_name: &str, price: &str) {
        if !self.notify_cards || self.webhook_url.is_empty() {
            return;
        }
        let settings = crate::data::get_global_settings();
        let tpl = if settings.discord_card_template.trim().is_empty() {
            "🃏 **{account}** dropped **{card}** in *{game}* ({price})"
        } else {
            settings.discord_card_template.as_str()
        };
        let description = crate::data::format_notification_template(
            tpl, username, game_name, card_name, price, price,
        );
        let payload = serde_json::json!({
            "embeds": [{
                "title": "🃏 Card Drop",
                "description": description,
                "color": 0x5865F2,
                "fields": [
                    {"name": "Account", "value": username, "inline": true},
                    {"name": "Game", "value": game_name, "inline": true},
                    {"name": "Card", "value": card_name, "inline": true},
                    {"name": "Price", "value": price, "inline": true},
                ],
                "footer": {"text": "SupBooster"},
                "timestamp": chrono::Utc::now().to_rfc3339(),
            }]
        });
        let _ = self.send_json(&payload);
    }

    /// Hata bildirimi gönderir
    pub fn notify_error(&self, username: &str, error: &str) {
        if !self.notify_errors || self.webhook_url.is_empty() {
            return;
        }
        let payload = serde_json::json!({
            "embeds": [{
                "title": "❌ Hata",
                "color": 0xED4245,
                "fields": [
                    {"name": "Hesap", "value": username, "inline": true},
                    {"name": "Hata", "value": error, "inline": false},
                ],
                "footer": {"text": "SupBooster"},
                "timestamp": chrono::Utc::now().to_rfc3339(),
            }]
        });
        let _ = self.send_json(&payload);
    }

    /// Durum değişikliği bildirimi gönderir
    pub fn notify_status_change(&self, username: &str, status: &AccountStatus) {
        if !self.notify_status || self.webhook_url.is_empty() {
            return;
        }
        let status_str = match status {
            AccountStatus::Boosting => "🚀 Boosting",
            AccountStatus::Idle => "😴 Idle",
            AccountStatus::Connecting => "🔗 Connecting",
            AccountStatus::Reconnecting { .. } => "🔄 Reconnecting",
            AccountStatus::PausedForGame { .. } => "⏸️ Paused",
            AccountStatus::AwaitingSteamGuard { .. } => "🔐 Awaiting Guard",
            AccountStatus::Error(_) => "❌ Error",
        };
        let payload = serde_json::json!({
            "embeds": [{
                "title": "📊 Durum Değişikliği",
                "color": 0x57F287,
                "fields": [
                    {"name": "Hesap", "value": username, "inline": true},
                    {"name": "Durum", "value": status_str, "inline": true},
                ],
                "footer": {"text": "SupBooster"},
                "timestamp": chrono::Utc::now().to_rfc3339(),
            }]
        });
        let _ = self.send_json(&payload);
    }

    fn send_json(&self, payload: &serde_json::Value) {
        if self.webhook_url.is_empty() {
            return;
        }
        let client = match crate::http_client::blocking_builder()
            .timeout(std::time::Duration::from_secs(8))
            .build()
        {
            Ok(c) => c,
            Err(_) => return,
        };
        let body = match serde_json::to_string(payload) {
            Ok(b) => b,
            Err(_) => return,
        };
        let _ = client
            .post(&self.webhook_url)
            .header("Content-Type", "application/json")
            .body(body)
            .send();
    }
}

/// Global Discord notifier (tek örn, settings'den başlatılır)
static DISCORD_NOTIFIER: std::sync::OnceLock<std::sync::Mutex<Option<DiscordNotifier>>> =
    std::sync::OnceLock::new();

pub fn init_discord_notifier(
    webhook_url: String,
    notify_cards: bool,
    notify_errors: bool,
    notify_status: bool,
) {
    let notifier = DiscordNotifier::new(webhook_url, notify_cards, notify_errors, notify_status);
    let _ = DISCORD_NOTIFIER.set(std::sync::Mutex::new(Some(notifier)));
}

/// Replaces the global notifier when settings change at runtime.
pub fn update_discord_notifier(
    webhook_url: String,
    notify_cards: bool,
    notify_errors: bool,
    notify_status: bool,
) {
    let notifier = DiscordNotifier::new(webhook_url, notify_cards, notify_errors, notify_status);
    if let Some(lock) = DISCORD_NOTIFIER.get() {
        *lock.lock().unwrap() = Some(notifier);
    } else {
        let _ = DISCORD_NOTIFIER.set(std::sync::Mutex::new(Some(notifier)));
    }
}

fn get_notifier_guard() -> Option<std::sync::MutexGuard<'static, Option<DiscordNotifier>>> {
    DISCORD_NOTIFIER.get().map(|m| m.lock().unwrap())
}

pub fn notify_card_drop(username: &str, game_name: &str, card_name: &str, price: &str) {
    if let Some(guard) = get_notifier_guard() {
        if let Some(ref notifier) = *guard {
            notifier.notify_card_drop(username, game_name, card_name, price);
        }
    }
}

pub fn notify_error(username: &str, error: &str) {
    if let Some(guard) = get_notifier_guard() {
        if let Some(ref notifier) = *guard {
            notifier.notify_error(username, error);
        }
    }
}

pub fn notify_status_change(username: &str, status: &AccountStatus) {
    if let Some(guard) = get_notifier_guard() {
        if let Some(ref notifier) = *guard {
            notifier.notify_status_change(username, status);
        }
    }
}
