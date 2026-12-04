use crate::logger;
use std::collections::HashSet;
use std::time::Duration;
use steam_vent::{Connection, ConnectionTrait};
use steam_vent_proto_steam::steammessages_clientserver_2::{
    CMsgClientRequestFreeLicense, CMsgClientRequestFreeLicenseResponse,
};

/// Curated list of verified permanently free Steam games that grant +1 / library licenses
/// when claimed via RequestFreeLicense (verified non-limited free titles on Steam Store).
pub const PLUS_ONE_FREE_APPS: &[(u32, &str)] = &[
    (11020, "TrackMania Nations Forever"),
    (232770, "POSTAL"),
    (265630, "Fistful of Frags"),
    (272060, "Serena"),
    (283880, "Heroine's Quest: The Herald of Ragnarok"),
    (304930, "Unturned"),
    (312990, "The Expendabros"),
    (317400, "Portal Stories: Mel"),
    (
        409160,
        "Dr. Langeskov, The Tiger, and The Terribly Cursed Emerald",
    ),
    (417860, "Emily is Away"),
    (489520, "Minion Masters"),
    (504370, "Battlerite"),
    (532840, "CAYNE"),
    (563560, "Alien Swarm: Reactive Drop"),
    (588430, "Fallout Shelter"),
    (599390, "Battle for Wesnoth"),
    (648390, "Marie's Room"),
    (698780, "Doki Doki Literature Club!"),
    (1171370, "The Supper"),
    (1241700, "There Is No Game: Jam Edition 2015"),
    (1281800, "Samsara Room"),
    (1289310, "Helltaker"),
    (1481400, "Dagon: by H. P. Lovecraft"),
    (1603980, "If On A Winter's Night, Four Travelers"),
];

#[derive(Debug, Clone)]
pub struct FreeGamesScanResult {
    pub promo_free: Vec<(u32, String)>,
    pub plus_one_free: Vec<(u32, String)>,
}

impl FreeGamesScanResult {
    pub fn all_appids(&self) -> Vec<u32> {
        let mut seen = HashSet::new();
        let mut ids = Vec::new();
        for (id, _) in self.promo_free.iter().chain(self.plus_one_free.iter()) {
            if *id > 0 && seen.insert(*id) {
                ids.push(*id);
            }
        }
        ids
    }
}

pub async fn claim_free_licenses(
    connection: &Connection,
    username: &str,
    appids: Vec<u32>,
) -> Vec<u32> {
    if appids.is_empty() {
        return Vec::new();
    }

    let mut granted_all = Vec::new();
    for chunk in appids.chunks(40) {
        let mut msg = CMsgClientRequestFreeLicense::new();
        msg.appids = chunk.to_vec();

        match tokio::time::timeout(
            Duration::from_secs(8),
            connection
                .job::<CMsgClientRequestFreeLicense, CMsgClientRequestFreeLicenseResponse>(msg),
        )
        .await
        {
            Ok(Ok(rsp)) => {
                let granted = rsp.granted_appids.clone();
                let pkgs = rsp.granted_packageids.len();
                if !granted.is_empty() || pkgs > 0 {
                    logger::log_success(&format!(
                        "🎁 [{}] Claimed {} free license(s) ({} package(s), AppIDs: {:?})",
                        username,
                        granted.len().max(pkgs),
                        pkgs,
                        granted
                    ));
                    granted_all.extend(granted);
                } else {
                    logger::log_info(&format!(
                        "🎁 [{}] Checked {} free AppID(s) — already owned or none newly granted (eresult={:?})",
                        username,
                        chunk.len(),
                        rsp.eresult
                    ));
                }
            }
            Ok(Err(e)) => {
                logger::log_warn(&format!(
                    "[{}] Error requesting free license: {}",
                    username, e
                ));
            }
            Err(_) => {
                logger::log_warn(&format!(
                    "[{}] Free license request timed out for {} AppID(s)",
                    username,
                    chunk.len()
                ));
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    granted_all
}

pub async fn find_featured_free_games() -> Vec<(u32, String)> {
    let client = match crate::http_client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
        .timeout(Duration::from_secs(10))
        .build()
    {
        Ok(c) => c,
        Err(_) => crate::http_client::get_client().clone(),
    };

    let mut seen = HashSet::new();
    let mut free_games = Vec::new();

    // 1. Check Steam featuredcategories for 100%-off promotions
    let featured_url = "https://store.steampowered.com/api/featuredcategories?cc=US&l=english";
    if let Ok(resp) = client.get(featured_url).send().await {
        if let Ok(json) = resp.json::<serde_json::Value>().await {
            for section in ["specials", "top_sellers", "new_releases", "coming_soon"] {
                if let Some(items) = json
                    .get(section)
                    .and_then(|s| s.get("items"))
                    .and_then(|i| i.as_array())
                {
                    for item in items {
                        let discount_percent = item
                            .get("discount_percent")
                            .and_then(|d| d.as_u64())
                            .unwrap_or(0);
                        let final_price = item
                            .get("final_price")
                            .and_then(|p| p.as_u64())
                            .unwrap_or(1);
                        let orig_price = item
                            .get("original_price")
                            .and_then(|p| p.as_u64())
                            .unwrap_or(0);
                        if discount_percent == 100 || (orig_price > 0 && final_price == 0) {
                            if let (Some(id), Some(name)) = (
                                item.get("id").and_then(|i| i.as_u64()),
                                item.get("name").and_then(|n| n.as_str()),
                            ) {
                                let app_id = id as u32;
                                if app_id > 0 && seen.insert(app_id) {
                                    free_games.push((app_id, name.to_string()));
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Check full Steam Store specials search (all currently 100%-discounted temporary free games)
    let search_url = "https://store.steampowered.com/search/results/?query=&start=0&count=100&specials=1&maxprice=free&cc=US&l=english&infinite=1";
    if let Ok(resp) = client.get(search_url).send().await {
        if let Ok(json) = resp.json::<serde_json::Value>().await {
            if let Some(html) = json.get("results_html").and_then(|h| h.as_str()) {
                for row in html.split("data-ds-appid=\"").skip(1) {
                    let appid_attr = row.split('"').next().unwrap_or("");
                    let title = row
                        .split("<span class=\"title\">")
                        .nth(1)
                        .and_then(|s| s.split("</span>").next())
                        .map(|t| t.trim().to_string())
                        .filter(|t| !t.is_empty());
                    for part in appid_attr.split(',') {
                        if let Ok(app_id) = part.trim().parse::<u32>() {
                            if app_id > 0 && seen.insert(app_id) {
                                free_games.push((
                                    app_id,
                                    title.clone().unwrap_or_else(|| format!("AppID {}", app_id)),
                                ));
                            }
                        }
                    }
                }
            }
        }
    }

    free_games
}

/// Scans for temporary 100%-off Steam Store promotions AND returns verified +1 free library games.
pub async fn find_all_claimable_free_games() -> FreeGamesScanResult {
    let promo_free = find_featured_free_games().await;
    let plus_one_free = PLUS_ONE_FREE_APPS
        .iter()
        .map(|(id, name)| (*id, (*name).to_string()))
        .collect();
    FreeGamesScanResult {
        promo_free,
        plus_one_free,
    }
}

/// Automatically walks up to 3 Steam Discovery Queues using a logged-in account's refresh token
/// (useful for claiming seasonal Steam Sale event trading cards across accounts).
pub async fn complete_discovery_queue(
    username: &str,
    refresh_token: Option<&str>,
    proxy_url: Option<&str>,
) -> Result<usize, String> {
    let token = refresh_token
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| "QR / refresh token required for Discovery Queue".to_string())?;

    let (session_id, steam_login_secure) =
        crate::inventory::get_steam_web_session(token, proxy_url).await?;

    let mut builder = crate::http_client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
        .timeout(Duration::from_secs(12));
    if let Some(p_str) = proxy_url.filter(|p| !p.trim().is_empty()) {
        if let Ok(prx) = reqwest::Proxy::all(p_str) {
            builder = builder.proxy(prx);
        }
    }
    let client = builder.build().map_err(|e| format!("HTTP error: {}", e))?;
    let cookie = format!(
        "sessionid={}; steamLoginSecure={};",
        session_id, steam_login_secure
    );

    let mut cleared_total = 0usize;
    for queue_pass in 0..3 {
        let gen_body = format!(
            "sessionid={}&queuetype=0",
            crate::data::urlencoding_encode(&session_id)
        );
        let resp = client
            .post("https://store.steampowered.com/explore/generatenewdiscoveryqueue")
            .header("Cookie", &cookie)
            .header("Referer", "https://store.steampowered.com/explore/")
            .header("Origin", "https://store.steampowered.com")
            .header(
                "Content-Type",
                "application/x-www-form-urlencoded; charset=UTF-8",
            )
            .body(gen_body)
            .send()
            .await
            .map_err(|e| format!("Discovery queue request failed: {}", e))?;

        let json: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("Discovery queue JSON error: {}", e))?;
        let queue_ids: Vec<u64> = json
            .get("queue")
            .and_then(|q| q.as_array())
            .map(|arr| arr.iter().filter_map(|v| v.as_u64()).collect())
            .unwrap_or_default();

        if queue_ids.is_empty() {
            break;
        }

        for app_id in queue_ids {
            let clear_body = format!(
                "appid_to_clear_from_queue={}&sessionid={}",
                app_id,
                crate::data::urlencoding_encode(&session_id)
            );
            let _ = client
                .post("https://store.steampowered.com/app/10")
                .header("Cookie", &cookie)
                .header(
                    "Referer",
                    &format!("https://store.steampowered.com/app/{}", app_id),
                )
                .header("Origin", "https://store.steampowered.com")
                .header(
                    "Content-Type",
                    "application/x-www-form-urlencoded; charset=UTF-8",
                )
                .body(clear_body)
                .send()
                .await;
            cleared_total += 1;
            tokio::time::sleep(Duration::from_millis(180)).await;
        }
        logger::log_info(&format!(
            "🧭 [{}] Completed Discovery Queue pass #{} ({} apps checked total)",
            username,
            queue_pass + 1,
            cleared_total
        ));
        tokio::time::sleep(Duration::from_millis(450)).await;
    }

    Ok(cleared_total)
}
