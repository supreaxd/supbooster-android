/// Hesap Sağlık Denetleyici — VAC ban, trade ban, limited account durumu kontrol eder.
/// Steam Web API ile gerçek ban durumunu sorgular; API anahtarı yoksa temel kontroller yapar.
use crate::data::Account;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthStatus {
    Healthy,  // Sorun yok
    Warning,  // Dikkat gerektirir (ör. limited account)
    Critical, // Ciddi sorun (VAC ban, trade ban)
    Unknown,  // Henüz kontrol edilmedi
}

impl HealthStatus {
    pub fn label(self, lang: crate::i18n::Language) -> &'static str {
        use crate::i18n::Language;
        match (self, lang) {
            (HealthStatus::Healthy, Language::English) => "🟢 Healthy",
            (HealthStatus::Healthy, Language::Turkish) => "🟢 Sağlıklı",
            (HealthStatus::Healthy, Language::Russian) => "🟢 Норма",
            (HealthStatus::Warning, Language::English) => "🟡 Warning",
            (HealthStatus::Warning, Language::Turkish) => "🟡 Uyarı",
            (HealthStatus::Warning, Language::Russian) => "🟡 Внимание",
            (HealthStatus::Critical, Language::English) => "🔴 Critical",
            (HealthStatus::Critical, Language::Turkish) => "🔴 Kritik",
            (HealthStatus::Critical, Language::Russian) => "🔴 Критично",
            (HealthStatus::Unknown, Language::English) => "⚪ Unknown",
            (HealthStatus::Unknown, Language::Turkish) => "⚪ Bilinmiyor",
            (HealthStatus::Unknown, Language::Russian) => "⚪ Неизвестно",
        }
    }

    /// RGB colour for UI badges.
    ///
    /// The shared core stays UI-agnostic: callers convert this tuple into their
    /// own colour type (egui on desktop, Compose/Canvas on Android).
    pub fn color(self) -> (u8, u8, u8) {
        match self {
            HealthStatus::Healthy => (80, 225, 130),
            HealthStatus::Warning => (255, 195, 65),
            HealthStatus::Critical => (255, 85, 85),
            HealthStatus::Unknown => (130, 140, 155),
        }
    }
}

/// Temel sağlık durumunu hesaplar (Steam Web API olmadan)
pub fn assess_health(account: &Account) -> HealthStatus {
    if account.vac_banned || account.trade_banned {
        return HealthStatus::Critical;
    }
    if account.limited_account || account.steam_id == 0 {
        return HealthStatus::Warning;
    }
    if account.refresh_token.is_none() {
        return HealthStatus::Warning;
    }
    HealthStatus::Healthy
}

/// Steam Web API ile ban durumunu sorgular (API anahtarı gereklidir)
pub fn check_steam_bans(steam_id: u64, api_key: &str) -> Result<(bool, bool), String> {
    let client = crate::http_client::blocking_builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| format!("HTTP client hatası: {}", e))?;

    let url = format!(
        "https://api.steampowered.com/ISteamUser/GetPlayerBans/v1/?key={}&steamids={}",
        api_key, steam_id
    );

    let resp = client
        .get(&url)
        .send()
        .map_err(|e| format!("İstek hatası: {}", e))?;
    let text = resp.text().map_err(|e| format!("Yanıt okunamadı: {}", e))?;

    let json: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("JSON hatası: {}", e))?;

    let players = json
        .get("players")
        .and_then(|p| p.as_array())
        .ok_or("Players bulunamadı")?;
    if let Some(player) = players.first() {
        let vac_banned = player
            .get("VACBanned")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let trade_banned = player
            .get("CommunityBanned")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        Ok((vac_banned, trade_banned))
    } else {
        Err("Oyuncu verisi bulunamadı".to_string())
    }
}
