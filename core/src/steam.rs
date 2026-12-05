use crate::data::get_global_settings;
use crate::data::{Account, AccountStatus, GameEntry, PersonaState};
use crate::debug_log::{self, PacketCategory, PacketDirection};
use crate::logger;
use crate::system_priority::{boost_started, boost_stopped, set_process_priority};
use chrono::Local;
use futures_util::StreamExt;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use steam_vent::auth::{
    AuthConfirmationHandler, DeviceConfirmationHandler, FileGuardDataStore,
    SharedSecretAuthConfirmationHandler, UserProvidedAuthConfirmationHandler,
};
use steam_vent::{Connection, ConnectionTrait, ServerList};
use steam_vent_proto_steam::enums::EPersonaStateFlag;
use steam_vent_proto_steam::steammessages_chat_steamclient::CChatRoom_IncomingChatMessage_Notification;
use steam_vent_proto_steam::steammessages_clientserver::{
    cmsg_client_games_played::GamePlayed, CMsgClientGamesPlayed,
};
use steam_vent_proto_steam::steammessages_clientserver_2::{
    CMsgClientItemAnnouncements, CMsgClientPlayingSessionState,
};
use steam_vent_proto_steam::steammessages_clientserver_friends::{
    CMsgClientChangeStatus, CMsgClientFriendMsg, CMsgClientFriendMsgIncoming,
};
use steam_vent_proto_steam::steammessages_friendmessages_steamclient::{
    CFriendMessages_IncomingMessage_Notification, CFriendMessages_SendMessage_Request,
    CFriendsMessages_GetActiveMessageSessions_Request,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::runtime::Runtime;
use tokio::sync::{mpsc, watch};

static RUNTIME: OnceLock<Runtime> = OnceLock::new();

pub fn get_runtime() -> &'static Runtime {
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("Failed to initialize Tokio runtime")
    })
}

/// Steam Guard machine tokens live in the app data directory.
///
/// `FileGuardDataStore::user_cache()` relies on `directories::ProjectDirs`,
/// which panics on Android because there is no `$HOME`. Keeping the file next
/// to the app data also makes the Android and Linux storage predictable.
fn guard_data_store() -> FileGuardDataStore {
    FileGuardDataStore::new(crate::paths::ensure_data_dir().join("machine_tokens.json"))
}

/// Discovers Steam CM servers through the shared rustls/webpki HTTP client.
/// Android has no `rustls-platform-verifier` backend, so the default client
/// would panic; this is the same path the connectivity POC verified.
async fn discover_servers() -> Result<ServerList, String> {
    let options = steam_vent::DiscoverOptions::default()
        .with_web_client(crate::http_client::get_client().clone());
    ServerList::discover_with(options)
        .await
        .map_err(|error| error.to_string())
}

pub enum BoostCommand {
    UpdatePresence {
        games: Vec<GameEntry>,
        custom_title: String,
        persona_state: PersonaState,
        afk_reply_custom: Option<String>,
    },
    ClaimFreeGames(Vec<u32>),
    Stop,
}

/// Checks whether `current_hour` falls within [start_hour, end_hour) supporting midnight wrap-around.
pub fn is_within_schedule(start_hour: u8, end_hour: u8, current_hour: u8) -> bool {
    let s = start_hour % 24;
    let e = end_hour % 24;
    let c = current_hour % 24;
    if s == e {
        true
    } else if s < e {
        c >= s && c < e
    } else {
        c >= s || c < e
    }
}

/// Dispatches a free-game license claim request to all currently connected account workers.
pub fn claim_free_games_all_active(appids: Vec<u32>) -> usize {
    if appids.is_empty() {
        return 0;
    }
    let workers = get_workers().lock().unwrap();
    let mut sent = 0usize;
    for w in workers.values() {
        if w.cmd_tx
            .send(BoostCommand::ClaimFreeGames(appids.clone()))
            .is_ok()
        {
            sent += 1;
        }
    }
    sent
}

struct ActiveWorker {
    guard_tx: Option<DuplexStream>,
    stop_tx: watch::Sender<bool>,
    cmd_tx: mpsc::UnboundedSender<BoostCommand>,
}

static WORKERS: OnceLock<Mutex<HashMap<u64, ActiveWorker>>> = OnceLock::new();

fn get_workers() -> &'static Mutex<HashMap<u64, ActiveWorker>> {
    WORKERS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn replace_case_insensitive(haystack: &str, needle: &str, replacement: &str) -> String {
    let mut result = String::new();
    let mut last_end = 0;
    let lower_haystack = haystack.to_lowercase();
    let lower_needle = needle.to_lowercase();

    for (start, _) in lower_haystack.match_indices(&lower_needle) {
        result.push_str(&haystack[last_end..start]);
        result.push_str(replacement);
        last_end = start + needle.len();
    }
    result.push_str(&haystack[last_end..]);
    result
}

/// Renders the presence title template for the UI preview without sending it
/// to Steam. Supports `(hours)`, `(games)`, `{time}`, `{date}` and their
/// `[...]` / `{...}` variants.
pub fn preview_dynamic_title(template: &str, hours: f64, games_count: usize) -> String {
    format_dynamic_title(template, hours, games_count)
}

fn format_dynamic_title(template: &str, hours: f64, games_count: usize) -> String {
    let now = Local::now();
    let hours_str = format!("{:.1}", hours);
    let hours_h_str = format!("{:.1}h", hours);
    let hours_int = format!("{}", hours as u64);
    let games_str = format!("{}", games_count);
    let time_str = now.format("%H:%M").to_string();
    let date_str = now.format("%d.%m").to_string();

    let mut result = template.to_string();

    // First handle tags with trailing 'h' or 'H' to avoid 'hh'
    for tag in &[
        "(hours)h", "(hours)H", "{hours}h", "{hours}H", "[hours]h", "[hours]H", "(hour)h",
        "(hour)H", "{hour}h", "{hour}H", "[hour]h", "[hour]H", "(saat)h", "(saat)H", "{saat}h",
        "{saat}H",
    ] {
        result = replace_case_insensitive(&result, tag, &hours_h_str);
    }

    let tokens = [
        ("hours", &hours_h_str),
        ("hour", &hours_h_str),
        ("hours_num", &hours_str),
        ("hours_int", &hours_int),
        ("saat", &hours_h_str),
        ("games", &games_str),
        ("game", &games_str),
        ("games_count", &games_str),
        ("oyun", &games_str),
        ("time", &time_str),
        ("clock", &time_str),
        ("zaman", &time_str),
        ("date", &date_str),
        ("tarih", &date_str),
    ];

    for (k, v) in &tokens {
        // Parentheses: (hours), (games), (time), (date), etc.
        result = replace_case_insensitive(&result, &format!("({})", k), v);
        // Curly braces: {hours}, {games}, {time}, {date}, etc.
        result = replace_case_insensitive(&result, &format!("{{{}}}", k), v);
        // Square brackets: [hours], [games], [time], [date], etc.
        result = replace_case_insensitive(&result, &format!("[{}]", k), v);
    }

    result
}

pub fn update_presence(
    account_id: u64,
    games: Vec<GameEntry>,
    custom_title: String,
    persona_state: PersonaState,
    afk_reply_custom: Option<String>,
) {
    let workers = get_workers().lock().unwrap();
    if let Some(worker) = workers.get(&account_id) {
        let _ = worker.cmd_tx.send(BoostCommand::UpdatePresence {
            games,
            custom_title,
            persona_state,
            afk_reply_custom,
        });
    }
}

pub fn start_boost(account: Arc<Mutex<Account>>) {
    // Sistem önceliğini ayarla (Normal / BelowNormal / Idle)
    let settings = get_global_settings();
    set_process_priority(&settings.process_priority);
    boost_started();

    let (
        id,
        username,
        password,
        _refresh_token,
        shared_secret,
        games,
        custom_title,
        persona_state,
        afk_reply_custom,
        proxy_url,
        backup_proxy_url,
        game_preset_enabled,
        preset_games,
        preset_start_hour,
        preset_end_hour,
    ) = {
        let a = account.lock().unwrap();
        (
            a.id,
            a.username.clone(),
            a.password.clone(),
            a.refresh_token.clone().filter(|t| !t.trim().is_empty()),
            a.shared_secret.clone().filter(|s| !s.trim().is_empty()),
            a.games.clone(),
            a.custom_title.clone(),
            a.persona_state,
            a.afk_reply_custom.clone(),
            a.proxy.clone(),
            a.backup_proxy.clone(),
            a.game_preset_enabled,
            a.preset_games.clone(),
            a.preset_start_hour,
            a.preset_end_hour,
        )
    };

    if username.trim().is_empty() {
        let mut a = account.lock().unwrap();
        a.status = AccountStatus::Error("Username cannot be empty!".to_string());
        return;
    }

    {
        let mut a = account.lock().unwrap();
        a.status = AccountStatus::Connecting;
    }

    logger::log_info(&format!("[{}] Starting boost...", username));
    debug_log::log_packet(
        &username,
        PacketDirection::Outbound,
        "Connect",
        "Initiating Steam server connection",
        PacketCategory::Session,
    );

    let (stop_tx, mut stop_rx) = watch::channel(false);
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<BoostCommand>();
    let (gui_tx, worker_rx) = tokio::io::duplex(256);
    let (worker_tx, mut gui_rx) = tokio::io::duplex(256);

    {
        let mut workers = get_workers().lock().unwrap();
        if let Some(old_worker) = workers.remove(&id) {
            let _ = old_worker.stop_tx.send(true);
            let _ = old_worker.cmd_tx.send(BoostCommand::Stop);
        }
        workers.insert(
            id,
            ActiveWorker {
                guard_tx: Some(gui_tx),
                stop_tx,
                cmd_tx,
            },
        );
    }

    let acc_for_task = account.clone();

    get_runtime().spawn(async move {
        let base_games = games.clone();
        let mut active_preset_window = game_preset_enabled
            && !preset_games.is_empty()
            && is_within_schedule(preset_start_hour, preset_end_hour, chrono::Timelike::hour(&Local::now()) as u8);
        let mut current_games = if active_preset_window { preset_games.clone() } else { games };
        let mut current_title = custom_title;
        let mut current_persona = persona_state;
        let mut current_afk_custom = afk_reply_custom;
        let mut afk_cooldowns: HashMap<u64, tokio::time::Instant> = HashMap::new();
        let mut title_rotation_index: usize = 0;
        let mut rotation_ticks: u32 = 0;
        let mut inventory_ticks: u32 = 0;
        let mut title_refresh_ticks: u32 = 0;
        let mut free_claim_ticks: u32 = 0;

        // Arka planda Steam Guard dinle
        let acc_guard_listener = acc_for_task.clone();
        let guard_user = username.clone();
        tokio::spawn(async move {
            let mut buf = [0u8; 256];
            if let Ok(n) = gui_rx.read(&mut buf).await {
                if n > 0 {
                    let prompt = String::from_utf8_lossy(&buf[..n]);
                    logger::log_warn(&format!("[{}] Steam Guard code or mobile confirmation required", guard_user));
                    let mut a = acc_guard_listener.lock().unwrap();
                    if matches!(a.status, AccountStatus::Connecting) {
                        a.status = AccountStatus::AwaitingSteamGuard {
                            hint: if prompt.contains("code") || prompt.contains("Code") {
                                "Enter the 5-digit Steam Guard code from email or Steam Mobile app.".to_string()
                            } else {
                                "Steam Guard confirmation pending (confirm on Steam Mobile or enter code).".to_string()
                            },
                        };
                    }
                }
            }
        });

        let mut worker_rx_opt = Some(worker_rx);
        let mut worker_tx_opt = Some(worker_tx);

        // Üstel Geri Çekilme (Exponential Backoff) ile bağlantı ve yeniden bağlanma döngüsü
        let mut reconnect_delay = 10u64;
        let mut reconnect_attempt = 0u32;

        'reconnect_loop: loop {
            if *stop_rx.borrow() || stop_rx.has_changed().is_err() {
                break;
            }

            // Sunucuları keşfet (15 sn zaman aşımı ile — bağlanılamazsa Waiting durumuna düşer)
            let discover_res = tokio::time::timeout(Duration::from_secs(15), discover_servers()).await;
            let server_list = match discover_res {
                Ok(Ok(sl)) => sl,
                Ok(Err(e)) => {
                    logger::log_warn(&format!("[{}] Unable to reach Steam servers: {}. Waiting {}s...", username, e, reconnect_delay));
                    debug_log::log_packet(&username, PacketDirection::Inbound, "ServerList::discover", &format!("Waiting: {}", e), PacketCategory::Session);
                    {
                        let mut a = acc_for_task.lock().unwrap();
                        a.status = AccountStatus::Reconnecting {
                            attempt: reconnect_attempt + 1,
                            retry_in_secs: reconnect_delay,
                        };
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(reconnect_delay)) => {}
                        res = stop_rx.changed() => {
                            if res.is_err() || *stop_rx.borrow() { break 'reconnect_loop; }
                        }
                    }
                    reconnect_delay = (reconnect_delay * 2).min(60);
                    reconnect_attempt += 1;
                    continue 'reconnect_loop;
                }
                Err(_) => {
                    logger::log_warn(&format!("[{}] Steam server discovery timed out. Waiting {}s...", username, reconnect_delay));
                    {
                        let mut a = acc_for_task.lock().unwrap();
                        a.status = AccountStatus::Reconnecting {
                            attempt: reconnect_attempt + 1,
                            retry_in_secs: reconnect_delay,
                        };
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(reconnect_delay)) => {}
                        res = stop_rx.changed() => {
                            if res.is_err() || *stop_rx.borrow() { break 'reconnect_loop; }
                        }
                    }
                    reconnect_delay = (reconnect_delay * 2).min(60);
                    reconnect_attempt += 1;
                    continue 'reconnect_loop;
                }
            };

            // Bağlantı kur
            let token_to_use = {
                let a = acc_for_task.lock().unwrap();
                a.refresh_token.clone()
            };

            let get_handler_streams = |rx_opt: &mut Option<tokio::io::DuplexStream>, tx_opt: &mut Option<tokio::io::DuplexStream>, id: u64, acc_ref: Arc<Mutex<Account>>| {
                if rx_opt.is_some() && tx_opt.is_some() {
                    (rx_opt.take().unwrap(), tx_opt.take().unwrap())
                } else {
                    let (new_gui_tx, new_worker_rx) = tokio::io::duplex(256);
                    let (new_worker_tx, mut new_gui_rx) = tokio::io::duplex(256);
                    if let Some(w) = get_workers().lock().unwrap().get_mut(&id) {
                        w.guard_tx = Some(new_gui_tx);
                    }
                    let acc_g = acc_ref.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 256];
                        if let Ok(n) = new_gui_rx.read(&mut buf).await {
                            if n > 0 {
                                let mut a = acc_g.lock().unwrap();
                                if matches!(a.status, AccountStatus::Connecting) {
                                    a.status = AccountStatus::AwaitingSteamGuard {
                                        hint: "Enter Steam Guard code or approve via mobile app.".into(),
                                    };
                                }
                            }
                        }
                    });
                    (new_worker_rx, new_worker_tx)
                }
            };

            let connection_res: Result<Connection, String> = if let Some(ref token) = token_to_use {
                match tokio::time::timeout(Duration::from_secs(20), Connection::access(&server_list, &username, token)).await {
                    Ok(Ok(conn)) => Ok(conn),
                    Ok(Err(err)) => {
                        if !password.is_empty() {
                            let (rx, tx) = get_handler_streams(&mut worker_rx_opt, &mut worker_tx_opt, id, acc_for_task.clone());
                            let handler = UserProvidedAuthConfirmationHandler::new(rx, tx);
                            Connection::login(
                                &server_list,
                                &username,
                                &password,
                                guard_data_store(),
                                handler.or(DeviceConfirmationHandler),
                            )
                            .await
                            .map_err(|e| e.to_string())
                        } else {
                            Err(err.to_string())
                        }
                    }
                    Err(_) => Err("Connection timed out while contacting Steam".to_string()),
                }
            } else if let Some(ref sec) = shared_secret {
                match tokio::time::timeout(
                    Duration::from_secs(25),
                    Connection::login(
                        &server_list,
                        &username,
                        &password,
                        guard_data_store(),
                        SharedSecretAuthConfirmationHandler::new(sec),
                    ),
                )
                .await
                {
                    Ok(Ok(c)) => Ok(c),
                    Ok(Err(e)) => Err(e.to_string()),
                    Err(_) => Err("Connection timed out while logging in".to_string()),
                }
            } else {
                let (rx, tx) = get_handler_streams(&mut worker_rx_opt, &mut worker_tx_opt, id, acc_for_task.clone());
                let handler = UserProvidedAuthConfirmationHandler::new(rx, tx);
                Connection::login(
                    &server_list,
                    &username,
                    &password,
                    guard_data_store(),
                    handler.or(DeviceConfirmationHandler),
                )
                .await
                .map_err(|e| e.to_string())
            };

            let connection = match connection_res {
                Ok(conn) => {
                    reconnect_delay = 10;
                    reconnect_attempt = 0;
                    conn
                }
                Err(err_str) => {
                    debug_log::log_packet(&username, PacketDirection::Inbound, "Login::Error", &err_str, PacketCategory::Session);
                    let is_fatal_auth = err_str.contains("InvalidPassword")
                        || err_str.contains("AccountDisabled")
                        || err_str.contains("AccountNotFound")
                        || ((err_str.contains("InvalidCredentials") || err_str.contains("AccessToken")) && password.is_empty());

                    if is_fatal_auth {
                        let language = crate::data::get_global_settings().language;
                        let friendly_err = if err_str.contains("InvalidCredentials")
                            || err_str.contains("AccessToken")
                        {
                            match language {
                                crate::i18n::Language::Turkish => {
                                    "Oturum anahtarı geçersiz veya süresi dolmuş. Lütfen QR kod ile tekrar giriş yapın.".to_string()
                                }
                                crate::i18n::Language::Russian => {
                                    "Ключ сессии недействителен или истёк. Войдите снова по QR-коду.".to_string()
                                }
                                crate::i18n::Language::English => {
                                    "Session key invalid or expired. Please log in via QR code again.".to_string()
                                }
                            }
                        } else if err_str.contains("InvalidPassword") {
                            match language {
                                crate::i18n::Language::Turkish => {
                                    "Girilen şifre hatalı!".to_string()
                                }
                                crate::i18n::Language::Russian => {
                                    "Неверный пароль!".to_string()
                                }
                                crate::i18n::Language::English => {
                                    "Invalid password entered!".to_string()
                                }
                            }
                        } else {
                            match language {
                                crate::i18n::Language::Turkish => {
                                    format!("Giriş başarısız: {}", err_str)
                                }
                                crate::i18n::Language::Russian => {
                                    format!("Ошибка входа: {}", err_str)
                                }
                                crate::i18n::Language::English => {
                                    format!("Login failed: {}", err_str)
                                }
                            }
                        };
                        logger::log_error(&format!("[{}] Login error: {}", username, err_str));
                        crate::discord::notify_error(&username, &friendly_err);
                        crate::notifications::notify_error(&username, &friendly_err);
                        let mut a = acc_for_task.lock().unwrap();
                        a.status = AccountStatus::Error(friendly_err);
                        return;
                    }

                    // Bağlanılamadığında hata yerine Waiting durumuna düş ve tekrar dene
                    logger::log_warn(&format!(
                        "[{}] Unable to connect to Steam ({}). Entering Waiting state for {}s (Attempt #{})...",
                        username, err_str, reconnect_delay, reconnect_attempt + 1
                    ));
                    {
                        let mut a = acc_for_task.lock().unwrap();
                        a.status = AccountStatus::Reconnecting {
                            attempt: reconnect_attempt + 1,
                            retry_in_secs: reconnect_delay,
                        };
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(reconnect_delay)) => {}
                        res = stop_rx.changed() => {
                            if res.is_err() || *stop_rx.borrow() { break 'reconnect_loop; }
                        }
                    }
                    reconnect_delay = (reconnect_delay * 2).min(60);
                    reconnect_attempt += 1;
                    continue 'reconnect_loop;
                }
            };

            // Subscribe IMMEDIATELY to playing session conflict stream BEFORE sending any RPC or GamesPlayed
            let mut session_stream = connection.on::<CMsgClientPlayingSessionState>();
            let mut modern_chat_stream = connection.on_notification::<CFriendMessages_IncomingMessage_Notification>();
            let mut chat_room_stream = connection.on_notification::<CChatRoom_IncomingChatMessage_Notification>();
            let mut legacy_friend_stream = connection.on::<CMsgClientFriendMsgIncoming>();
            let mut item_announcement_stream = connection.on::<CMsgClientItemAnnouncements>();
            let mut is_paused_for_game = false;
            let mut is_paused_for_schedule = false;
            let mut initial_playing_app: u32 = 0;

            // Giriş başarılı, token'ı kaydet
            {
                let mut a = acc_for_task.lock().unwrap();
                a.status = AccountStatus::Boosting;
                if let Some(token) = connection.access_token() {
                    a.refresh_token = Some(token.to_string());
                }
            }
            logger::log_success(&format!("[{}] Steam connection established! Hour boosting active.", username));
            crate::discord::notify_status_change(&username, &AccountStatus::Boosting);
            crate::notifications::notify_status(
                &username,
                match crate::data::get_global_settings().language {
                    crate::i18n::Language::Turkish => "Boosting aktif",
                    crate::i18n::Language::Russian => "Буст активен",
                    crate::i18n::Language::English => "Boosting active",
                },
            );
            debug_log::log_packet(&username, PacketDirection::Inbound, "Login::Success", "Steam session opened", PacketCategory::Session);

            let my_steam_id = u64::from(connection.steam_id());

            // Steam ID'yi Account struct'ına kaydet (inventory/owned-games için)
            {
                let mut a = acc_for_task.lock().unwrap();
                a.steam_id = my_steam_id;
            }

            // Query Steam player service for all owned games in the library
            let owned_games_req = steam_vent_proto_steam::steammessages_player_steamclient::CPlayer_GetOwnedGames_Request {
                steamid: Some(my_steam_id),
                include_appinfo: Some(true),
                include_played_free_games: Some(true),
                ..Default::default()
            };
            if let Ok(owned_resp) = connection.service_method(owned_games_req).await {
                let mut owned: Vec<GameEntry> = owned_resp.games.into_iter().map(|g| {
                    let name = g.name.clone().unwrap_or_else(|| format!("AppID {}", g.appid()));
                    GameEntry::new(g.appid() as u32, name)
                }).collect();
                owned.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
                logger::log_success(&format!("[{}] Loaded {} owned games from Steam library.", username, owned.len()));
                {
                    let mut a = acc_for_task.lock().unwrap();
                    a.owned_games = owned.clone();
                    // Fresh accounts start with an empty list; adopt the whole
                    // Steam library so boosting works right after login.
                    if a.games.is_empty() && !owned.is_empty() {
                        a.games = owned.clone();
                        current_games = owned.clone();
                    }
                }
                crate::inventory::store_owned_games_cache(my_steam_id, owned);
            }

            // Durum ve Oyun Paketlerini Oluşturma Fonksiyonu
            let build_presence = |games: &[GameEntry], custom_title: &str, persona: PersonaState, hours: f64| {
                let mut status_msg = CMsgClientChangeStatus::new();
                status_msg.persona_state = Some(persona.to_u32());
                status_msg.persona_state_flags = Some(
                    EPersonaStateFlag::k_EPersonaStateFlag_ClientTypeMobile as u32
                        | EPersonaStateFlag::k_EPersonaStateFlag_HasRichPresence as u32,
                );

                let mut games_msg = CMsgClientGamesPlayed::new();
                games_msg.client_os_type = Some(20); // Windows 10 64-bit

                let dyn_title = format_dynamic_title(custom_title.trim(), hours, games.len());

                // Çoklu Oyun Kasma (Steam max 32 eşzamanlı oyun destekler)
                if !dyn_title.is_empty() {
                    let mut custom_entry = GamePlayed::new();
                    custom_entry.set_game_id(15190414816125648896);
                    custom_entry.set_game_extra_info(dyn_title.clone());
                    games_msg.games_played.push(custom_entry);
                }

                for g in games {
                    let mut entry = GamePlayed::new();
                    entry.set_game_id(g.app_id as u64);
                    games_msg.games_played.push(entry);
                }

                (status_msg, games_msg)
            };

            let hours_now = { acc_for_task.lock().unwrap().hours_boosted };
            let (mut status_msg, mut games_msg) = build_presence(&current_games, &current_title, current_persona, hours_now);

            // İlk paketleri gönder (önce tamponda bekleyen CMsgClientPlayingSessionState kontrolü yap)
            while let Ok(Some(Ok(st))) = tokio::time::timeout(Duration::from_millis(80), session_stream.next()).await {
                let is_blocked = st.playing_blocked.unwrap_or(false);
                let playing_app = st.playing_app.unwrap_or(0);
                if is_blocked {
                    is_paused_for_game = true;
                    initial_playing_app = playing_app;
                } else {
                    is_paused_for_game = false;
                    initial_playing_app = 0;
                }
            }

            let _ = connection.send(status_msg.clone()).await;
            debug_log::log_packet(&username, PacketDirection::Outbound, "CMsgClientChangeStatus", &format!("Persona: {:?}", current_persona), PacketCategory::Presence);

            let init_settings = crate::data::get_global_settings();
            if init_settings.enable_scheduler {
                let now_hour = chrono::Timelike::hour(&Local::now()) as u8;
                if !is_within_schedule(init_settings.scheduler_start_hour, init_settings.scheduler_end_hour, now_hour) {
                    is_paused_for_schedule = true;
                }
            }

            if is_paused_for_game {
                let app_name = {
                    let mut a = acc_for_task.lock().unwrap();
                    let name = a
                        .owned_games
                        .iter()
                        .find(|g| g.app_id == initial_playing_app)
                        .map(|g| g.name.clone())
                        .unwrap_or_else(|| {
                            if initial_playing_app > 0 {
                                format!("AppID {}", initial_playing_app)
                            } else {
                                "Steam Game".to_string()
                            }
                        });
                    a.status = AccountStatus::PausedForGame {
                        app_id: initial_playing_app,
                        app_name: name.clone(),
                    };
                    name
                };
                logger::log_warn(&format!("[{}] 🎮 Already in-game ({}). Boosting paused!", username, app_name));
            } else if is_paused_for_schedule {
                logger::log_info(&format!(
                    "[{}] 🕒 Outside scheduled hours ({:02}:00 - {:02}:00). Waiting for schedule window...",
                    username, init_settings.scheduler_start_hour, init_settings.scheduler_end_hour
                ));
            } else if let Err(e) = connection.send(games_msg.clone()).await {
                logger::log_error(&format!("[{}] Failed to send games played packet: {}", username, e));
            } else {
                let dyn_title = format_dynamic_title(current_title.trim(), hours_now, current_games.len());
                let title_info = if !dyn_title.is_empty() {
                    format!(". Custom Title: '{}'", dyn_title)
                } else {
                    String::new()
                };
                logger::log_info(&format!(
                    "[{}] Games played packet sent ({} games active){}",
                    username, current_games.len(), title_info
                ));
                debug_log::log_packet(
                    &username,
                    PacketDirection::Outbound,
                    "CMsgClientGamesPlayed",
                    &format!("{} games | Title: '{}'", current_games.len(), dyn_title),
                    PacketCategory::Presence,
                );
            }

            // Modern Steam Chat oturumunu aktifleştir
            let mut req_sessions = CFriendsMessages_GetActiveMessageSessions_Request::new();
            req_sessions.set_lastmessage_since(0);
            req_sessions.set_only_sessions_with_messages(false);
            if let Err(e) = connection.service_method(req_sessions).await {
                logger::log_warn(&format!("[{}] Chat session init: {}", username, e));
            } else {
                logger::log_info(&format!("[{}] Modern Steam Chat session activated.", username));
                debug_log::log_packet(&username, PacketDirection::Outbound, "FriendMessages.GetActiveMessageSessions#1", "Chat session opened", PacketCategory::Chat);
            }

            // İlk envanter kontrolü (yedek proxy fallback destekli)
            let inv_user = username.clone();
            let inv_proxy = proxy_url.clone();
            let inv_backup = backup_proxy_url.clone();
            tokio::spawn(async move {
                // Steam returns empty inventory payloads when several accounts
                // hit the endpoint immediately after login. Wait for the
                // session to settle and stagger the accounts so the first
                // check reports real counts instead of zeros.
                let stagger_secs = 60 + (my_steam_id % 30);
                tokio::time::sleep(Duration::from_secs(stagger_secs)).await;
                let chosen = crate::inventory::pick_working_proxy(inv_proxy, inv_backup).await;
                crate::inventory::check_inventory_tracker(inv_user, my_steam_id, chosen).await;
            });

            let mut interval = tokio::time::interval_at(
                tokio::time::Instant::now() + Duration::from_secs(60),
                Duration::from_secs(60),
            );

            let reply_to_friend = |conn: Connection, user: String, target_id: u64, text: String| {
                tokio::spawn(async move {
                    debug_log::log_packet(
                        &user,
                        PacketDirection::Outbound,
                        "FriendMessages.SendMessage#1",
                        &format!("Target: {} | Reply: \"{}\"", target_id, text),
                        PacketCategory::Chat,
                    );

                    let mut modern_req = CFriendMessages_SendMessage_Request::new();
                    modern_req.set_steamid(target_id);
                    modern_req.set_chat_entry_type(1);
                    modern_req.set_message(text.clone());
                    modern_req.set_contains_bbcode(false);
                    modern_req.set_echo_to_sender(true);

                    let modern_res = conn.service_method(modern_req).await;

                    if modern_res.is_ok() {
                        logger::log_success(&format!(
                            "💬 [AFK REPLIED] [{}] -> Friend ({}) | Message: \"{}\"",
                            user, target_id, text
                        ));
                    } else {
                        let mut legacy_reply = CMsgClientFriendMsg::new();
                        legacy_reply.set_steamid(target_id);
                        legacy_reply.set_chat_entry_type(1);
                        legacy_reply.set_message(text.as_bytes().to_vec());
                        let legacy_res = conn.send(legacy_reply).await;

                        if legacy_res.is_ok() {
                            logger::log_success(&format!(
                                "💬 [AFK REPLIED] [{}] -> Friend ({}) | Message: \"{}\"",
                                user, target_id, text
                            ));
                        } else {
                            logger::log_warn(&format!(
                                "[{}] Failed to deliver AFK reply. Modern: {:?}, Legacy: {:?}",
                                user,
                                modern_res.err(),
                                legacy_res.err()
                            ));
                        }
                    }
                });
            };

            loop {
                tokio::select! {
                    // 1. Gerçek oyun oturum çakışması algılama (Auto-Pause & Auto-Resume)
                    msg_res = session_stream.next() => {
                        match msg_res {
                            Some(Ok(session_state)) => {
                                let is_blocked = session_state.playing_blocked.unwrap_or(false);
                                let playing_app = session_state.playing_app.unwrap_or(0);
                                debug_log::log_packet(
                                    &username,
                                    PacketDirection::Inbound,
                                    "CMsgClientPlayingSessionState",
                                    &format!("Blocked: {}, App: {}", is_blocked, playing_app),
                                    PacketCategory::Session,
                                );

                                if is_blocked {
                                    if !is_paused_for_game {
                                        is_paused_for_game = true;
                                        let empty_msg = CMsgClientGamesPlayed::new();
                                        let _ = connection.send(empty_msg).await;
                                    }
                                    let resolved_name = {
                                        let mut a = acc_for_task.lock().unwrap();
                                        let name = a
                                            .owned_games
                                            .iter()
                                            .find(|g| g.app_id == playing_app)
                                            .map(|g| g.name.clone())
                                            .unwrap_or_else(|| {
                                                if playing_app > 0 {
                                                    format!("AppID {}", playing_app)
                                                } else {
                                                    "Steam Game".to_string()
                                                }
                                            });
                                        a.status = AccountStatus::PausedForGame {
                                            app_id: playing_app,
                                            app_name: name.clone(),
                                        };
                                        name
                                    };
                                    logger::log_warn(&format!("[{}] 🎮 Real game detected ({}). Boosting paused!", username, resolved_name));
                                } else if !is_blocked && is_paused_for_game {
                                    is_paused_for_game = false;
                                    logger::log_success(&format!("[{}] 🎮 Real game closed. Resuming hour boosting!", username));
                                    let hours = { acc_for_task.lock().unwrap().hours_boosted };
                                    let (s_msg, g_msg) = build_presence(&current_games, &current_title, current_persona, hours);
                                    status_msg = s_msg;
                                    games_msg = g_msg;
                                    let _ = connection.send(status_msg.clone()).await;
                                    let _ = connection.send(games_msg.clone()).await;
                                    let mut a = acc_for_task.lock().unwrap();
                                    a.status = AccountStatus::Boosting;
                                }
                            }
                            Some(Err(e)) => {
                                logger::log_warn(&format!("[{}] Connection stream error: {}. Reconnecting...", username, e));
                                break;
                            }
                            None => {
                                logger::log_warn(&format!("[{}] Steam connection closed. Reconnecting...", username));
                                break;
                            }
                        }
                    }

                    // 2. Canlı Hot-Reload (Arayüzden ayar/oyun/başlık değiştiğinde kesintisiz güncelleme)
                    Some(cmd) = cmd_rx.recv() => {
                        match cmd {
                            BoostCommand::UpdatePresence { games, custom_title, persona_state, afk_reply_custom } => {
                                current_games = games;
                                current_title = custom_title;
                                current_persona = persona_state;
                                current_afk_custom = afk_reply_custom;
                                let hours = { acc_for_task.lock().unwrap().hours_boosted };
                                let dyn_title = format_dynamic_title(current_title.trim(), hours, current_games.len());
                                let title_info = if !dyn_title.is_empty() {
                                    format!(" | Custom Title: '{}'", dyn_title)
                                } else {
                                    String::new()
                                };
                                logger::log_info(&format!(
                                    "[{}] Live settings updated (Hot-Reload): {} games, {:.1}h{}. Sending presence to Steam...",
                                    username, current_games.len(), hours, title_info
                                ));
                                let (s_msg, g_msg) = build_presence(&current_games, &current_title, current_persona, hours);
                                status_msg = s_msg;
                                games_msg = g_msg;
                                if !is_paused_for_game && !is_paused_for_schedule {
                                    let _ = connection.send(status_msg.clone()).await;
                                    let _ = connection.send(games_msg.clone()).await;
                                }
                            }
                            BoostCommand::ClaimFreeGames(appids) => {
                                let conn_c = connection.clone();
                                let user_c = username.clone();
                                let acc_c = acc_for_task.clone();
                                tokio::spawn(async move {
                                    let to_claim: Vec<u32> = {
                                        let a = acc_c.lock().unwrap();
                                        appids
                                            .into_iter()
                                            .filter(|id| !a.owned_games.iter().any(|g| g.app_id == *id))
                                            .collect()
                                    };
                                    if !to_claim.is_empty() {
                                        let granted = crate::free_games::claim_free_licenses(&conn_c, &user_c, to_claim).await;
                                        if !granted.is_empty() {
                                            let mut a = acc_c.lock().unwrap();
                                            for gid in granted {
                                                if !a.owned_games.iter().any(|g| g.app_id == gid) {
                                                    let name = crate::free_games::PLUS_ONE_FREE_APPS
                                                        .iter()
                                                        .find(|(id, _)| *id == gid)
                                                        .map(|(_, n)| (*n).to_string())
                                                        .unwrap_or_else(|| format!("AppID {}", gid));
                                                    a.owned_games.push(GameEntry::new(gid, name));
                                                }
                                            }
                                            let owned_clone = a.owned_games.clone();
                                            let sid = a.steam_id;
                                            drop(a);
                                            if sid != 0 {
                                                crate::inventory::store_owned_games_cache(sid, owned_clone);
                                            }
                                        }
                                    }
                                });
                            }
                            BoostCommand::Stop => {
                                break;
                            }
                        }
                    }

                    // 3. Modern Steam Chat Arkadaş Mesajı
                    Some(Ok(msg_notif)) = modern_chat_stream.next() => {
                        let from_id = msg_notif.steamid_friend();
                        let entry_type = msg_notif.chat_entry_type.unwrap_or(1);
                        let is_echo = msg_notif.local_echo.unwrap_or(false);
                        let text = msg_notif.message.as_deref().unwrap_or("");

                        debug_log::log_packet(
                            &username,
                            PacketDirection::Inbound,
                            "FriendMessagesClient.IncomingMessage#1",
                            &format!("From: {} | Message: \"{}\"", from_id, text),
                            PacketCategory::Chat,
                        );

                        let from_username = crate::telegram::get_runtime_accounts()
                            .iter()
                            .find_map(|arc| arc.lock().ok().and_then(|a| if a.steam_id == from_id { Some(a.username.clone()) } else { None }))
                            .unwrap_or_else(|| "Friend".to_string());
                        logger::log_info(&format!("[{}] 📩 Chat message received from {}: \"{}\"", username, from_username, text));

                        if from_id > 0 && from_id != my_steam_id && !is_echo && (entry_type == 1 || entry_type == 0) {
                            let global_settings = crate::data::get_global_settings();
                            let is_afk_active = global_settings.afk_auto_reply;

                            if is_afk_active {
                                let cooldown_dur = Duration::from_secs((global_settings.afk_cooldown_mins.max(1) as u64) * 60);
                                let now = tokio::time::Instant::now();
                                let should_reply = match afk_cooldowns.get(&from_id) {
                                    Some(last_time) => now.duration_since(*last_time) >= cooldown_dur,
                                    None => true,
                                };

                                if should_reply {
                                    afk_cooldowns.insert(from_id, now);
                                    let reply_text = current_afk_custom
                                        .as_ref()
                                        .filter(|s| !s.trim().is_empty())
                                        .cloned()
                                        .unwrap_or_else(|| global_settings.afk_reply_message.clone());

                                    reply_to_friend(connection.clone(), username.clone(), from_id, reply_text.clone());
                                } else {
                                    logger::log_info(&format!("[{}] Cooldown active ({} min) for friend ({}).", username, global_settings.afk_cooldown_mins, from_id));
                                }
                            }
                        }
                    }

                    // 4. Steam Chat Room / Grup Mesajı
                    Some(Ok(chat_notif)) = chat_room_stream.next() => {
                        let from_id = chat_notif.steamid_sender.unwrap_or(0);
                        let text = chat_notif.message.as_deref().unwrap_or("");

                        debug_log::log_packet(
                            &username,
                            PacketDirection::Inbound,
                            "ChatRoomClient.NotifyIncomingChatMessage#1",
                            &format!("Sender: {} | Message: \"{}\"", from_id, text),
                            PacketCategory::Chat,
                        );

                        if from_id > 0 && from_id != my_steam_id {
                            let global_settings = crate::data::get_global_settings();
                            let is_afk_active = global_settings.afk_auto_reply;

                            if is_afk_active {
                                let cooldown_dur = Duration::from_secs((global_settings.afk_cooldown_mins.max(1) as u64) * 60);
                                let now = tokio::time::Instant::now();
                                let should_reply = match afk_cooldowns.get(&from_id) {
                                    Some(last_time) => now.duration_since(*last_time) >= cooldown_dur,
                                    None => true,
                                };

                                if should_reply {
                                    afk_cooldowns.insert(from_id, now);
                                    let reply_text = current_afk_custom
                                        .as_ref()
                                        .filter(|s| !s.trim().is_empty())
                                        .cloned()
                                        .unwrap_or_else(|| global_settings.afk_reply_message.clone());

                                    reply_to_friend(connection.clone(), username.clone(), from_id, reply_text);
                                }
                            }
                        }
                    }

                    // 5. Eski Steam Protokolü Arkadaş Mesajı (Legacy Fallback)
                    Some(Ok(friend_msg)) = legacy_friend_stream.next() => {
                        let from_id = friend_msg.steamid_from();
                        let entry_type = friend_msg.chat_entry_type.unwrap_or(0);
                        let msg_bytes = friend_msg.message.as_deref().unwrap_or(&[]);
                        let text = String::from_utf8_lossy(msg_bytes);

                        debug_log::log_packet(
                            &username,
                            PacketDirection::Inbound,
                            "CMsgClientFriendMsgIncoming",
                            &format!("Sender: {} | Message: \"{}\"", from_id, text),
                            PacketCategory::Chat,
                        );

                        if from_id > 0 && from_id != my_steam_id && entry_type == 1 {
                            let global_settings = crate::data::get_global_settings();
                            let is_afk_active = global_settings.afk_auto_reply;

                            if is_afk_active {
                                let cooldown_dur = Duration::from_secs((global_settings.afk_cooldown_mins.max(1) as u64) * 60);
                                let now = tokio::time::Instant::now();
                                let should_reply = match afk_cooldowns.get(&from_id) {
                                    Some(last_time) => now.duration_since(*last_time) >= cooldown_dur,
                                    None => true,
                                };

                                if should_reply {
                                    afk_cooldowns.insert(from_id, now);
                                    let reply_text = current_afk_custom
                                        .as_ref()
                                        .filter(|s| !s.trim().is_empty())
                                        .cloned()
                                        .unwrap_or_else(|| global_settings.afk_reply_message.clone());

                                    reply_to_friend(connection.clone(), username.clone(), from_id, reply_text);
                                }
                            }
                        }
                    }

                    // 6. Steam Koleksiyon Kartı & Yeni Envanter Öğesi Bildirimi
                    Some(Ok(item_announcement)) = item_announcement_stream.next() => {
                        let global_settings = crate::data::get_global_settings();
                        if global_settings.card_drop_tracking {
                            let items = item_announcement.unseen_items.clone();
                            let user_name = username.clone();
                            let games_clone = current_games.clone();

                            tokio::spawn(async move {
                                for item in items {
                                    let source_app = if item.source_appid.unwrap_or(0) > 0 {
                                        item.source_appid.unwrap_or(0)
                                    } else {
                                        item.appid.unwrap_or(0)
                                    };
                                    let asset_id = item.asset_id;
                                    process_card_drop(user_name.clone(), my_steam_id, source_app, asset_id, games_clone.clone()).await;
                                }
                            });
                        } else if global_settings.auto_send_drops_to_main || global_settings.auto_send_all_items_to_main {
                            let all_items = global_settings.auto_send_all_items_to_main;
                            let user_name = username.clone();
                            tokio::spawn(async move {
                                crate::inventory::trigger_auto_send_to_main(my_steam_id, user_name, all_items).await;
                            });
                        }
                    }

                    // 7. 60 saniyelik Keepalive, Zamanlayıcı, Hedef Saat, Ücretsiz Oyun & Başlık Döngüsü
                    _ = interval.tick() => {
                        let global_settings = crate::data::get_global_settings();

                        // Per-account scheduled secondary game profile preset check
                        if game_preset_enabled && !preset_games.is_empty() {
                            let now_hour = chrono::Timelike::hour(&Local::now()) as u8;
                            let want_preset = is_within_schedule(preset_start_hour, preset_end_hour, now_hour);
                            if want_preset != active_preset_window {
                                active_preset_window = want_preset;
                                current_games = if want_preset { preset_games.clone() } else { base_games.clone() };
                                if !is_paused_for_game && !is_paused_for_schedule {
                                    let h = { acc_for_task.lock().unwrap().hours_boosted };
                                    let (s_msg, g_msg) = build_presence(&current_games, &current_title, current_persona, h);
                                    status_msg = s_msg;
                                    games_msg = g_msg;
                                    let _ = connection.send(status_msg.clone()).await;
                                    let _ = connection.send(games_msg.clone()).await;
                                    logger::log_info(&format!(
                                        "[{}] 🎮 Game profile switched -> {} ({} games)",
                                        username,
                                        if want_preset { "Scheduled Preset" } else { "Default" },
                                        current_games.len()
                                    ));
                                }
                            }
                        }

                        // Scheduler (saat aralığı) kontrolü
                        if global_settings.enable_scheduler {
                            let now_hour = chrono::Timelike::hour(&Local::now()) as u8;
                            let in_window = is_within_schedule(
                                global_settings.scheduler_start_hour,
                                global_settings.scheduler_end_hour,
                                now_hour,
                            );
                            if !in_window && !is_paused_for_schedule {
                                is_paused_for_schedule = true;
                                let _ = connection.send(CMsgClientGamesPlayed::new()).await;
                                logger::log_info(&format!(
                                    "[{}] 🕒 Scheduled hours ended ({:02}:00 - {:02}:00). Game boost paused until next window.",
                                    username, global_settings.scheduler_start_hour, global_settings.scheduler_end_hour
                                ));
                            } else if in_window && is_paused_for_schedule {
                                is_paused_for_schedule = false;
                                if !is_paused_for_game {
                                    let h = { acc_for_task.lock().unwrap().hours_boosted };
                                    let (s_msg, g_msg) = build_presence(&current_games, &current_title, current_persona, h);
                                    status_msg = s_msg;
                                    games_msg = g_msg;
                                    let _ = connection.send(status_msg.clone()).await;
                                    let _ = connection.send(games_msg.clone()).await;
                                    logger::log_success(&format!("[{}] 🕒 Scheduled window started — resuming boost!", username));
                                }
                            }
                        } else if is_paused_for_schedule {
                            is_paused_for_schedule = false;
                            if !is_paused_for_game {
                                let h = { acc_for_task.lock().unwrap().hours_boosted };
                                let (s_msg, g_msg) = build_presence(&current_games, &current_title, current_persona, h);
                                status_msg = s_msg;
                                games_msg = g_msg;
                                let _ = connection.send(status_msg.clone()).await;
                                let _ = connection.send(games_msg.clone()).await;
                            }
                        }

                        // Otomatik ücretsiz oyun alma (ayar açıksa: geçici %100 indirimler + unowned +1 oyunlar)
                        if global_settings.auto_claim_free_games {
                            free_claim_ticks += 1;
                            let claim_every = global_settings.auto_claim_interval_mins.max(10);
                            if free_claim_ticks >= claim_every {
                                free_claim_ticks = 0;
                                let conn_c = connection.clone();
                                let user_c = username.clone();
                                let acc_c = acc_for_task.clone();
                                tokio::spawn(async move {
                                    let scan = crate::free_games::find_all_claimable_free_games().await;
                                    let ids: Vec<u32> = {
                                        let a = acc_c.lock().unwrap();
                                        scan.all_appids()
                                            .into_iter()
                                            .filter(|id| !a.owned_games.iter().any(|g| g.app_id == *id))
                                            .collect()
                                    };
                                    if !ids.is_empty() {
                                        let _ = crate::free_games::claim_free_licenses(&conn_c, &user_c, ids).await;
                                    }
                                });
                            }
                        }

                        if !is_paused_for_game && !is_paused_for_schedule {
                            let mut presence_changed = false;
                            let mut finished_names: Vec<String> = Vec::new();
                            let delta_h = 1.0 / 60.0;

                            for g in &mut current_games {
                                g.boosted_hours += delta_h;
                            }
                            current_games.retain(|g| {
                                if let Some(target) = g.target_hours {
                                    if target > 0.0 && g.boosted_hours >= target {
                                        finished_names.push(format!("{} ({:.1}h/{:.1}h)", g.name, g.boosted_hours, target));
                                        return false;
                                    }
                                }
                                true
                            });

                            let hours = {
                                let mut a = acc_for_task.lock().unwrap();
                                if !matches!(a.status, AccountStatus::Boosting) {
                                    break;
                                }
                                a.hours_boosted += delta_h;
                                for ag in &mut a.games {
                                    if let Some(cg) = current_games.iter().find(|c| c.app_id == ag.app_id) {
                                        ag.boosted_hours = cg.boosted_hours;
                                    } else if let Some(target) = ag.target_hours {
                                        if target > 0.0 && ag.boosted_hours + delta_h >= target {
                                            ag.boosted_hours = target;
                                        }
                                    }
                                }
                                if !finished_names.is_empty() {
                                    a.games.retain(|ag| current_games.iter().any(|c| c.app_id == ag.app_id));
                                }
                                a.hours_boosted
                            };

                            if !finished_names.is_empty() {
                                logger::log_success(&format!(
                                    "[{}] 🎯 Target hours reached for: {}. Removed from active boost.",
                                    username,
                                    finished_names.join(", ")
                                ));
                                presence_changed = true;
                                if current_games.is_empty() && current_title.trim().is_empty() {
                                    logger::log_info(&format!("[{}] All game hour targets completed. Stopping boost.", username));
                                    let _ = connection.send(CMsgClientGamesPlayed::new()).await;
                                    let mut a = acc_for_task.lock().unwrap();
                                    a.status = AccountStatus::Idle;
                                    return;
                                }
                            }

                            // Dinamik Başlık Döngüsü (Smart Status Scenarios)
                            rotation_ticks += 1;
                            if global_settings.title_rotation && !global_settings.title_rotation_list.is_empty() {
                                let interval_ticks = (global_settings.title_rotation_interval_secs / 60).max(1);
                                if rotation_ticks >= interval_ticks {
                                    rotation_ticks = 0;
                                    title_rotation_index = (title_rotation_index + 1) % global_settings.title_rotation_list.len();
                                    current_title = global_settings.title_rotation_list[title_rotation_index].clone();
                                    logger::log_info(&format!("[{}] 🔄 Dynamic title rotated: \"{}\"", username, current_title));
                                    presence_changed = true;
                                }
                            }

                            // Envanter Takibi (Her 15 dakikada bir kontrol)
                            inventory_ticks += 1;
                            if global_settings.inventory_tracking && inventory_ticks >= (global_settings.auto_claim_interval_mins.min(15)) {
                                inventory_ticks = 0;
                                let inv_u = username.clone();
                                let inv_p = proxy_url.clone();
                                tokio::spawn(async move {
                                    crate::inventory::check_inventory_tracker(inv_u, my_steam_id, inv_p).await;
                                });
                            }

                            // 10 dakikalık Başlık ve Saat/Dakika Yenilemesi (Title Auto-Refresh)
                            title_refresh_ticks += 1;
                            if title_refresh_ticks >= 10 {
                                title_refresh_ticks = 0;
                                let dyn_title = format_dynamic_title(current_title.trim(), hours, current_games.len());
                                logger::log_info(&format!("[{}] 🔄 10-minute dynamic title refresh: \"{}\" ({:.1}h)", username, dyn_title, hours));
                                presence_changed = true;
                            }

                            // Sadece başlık/varlık değiştiğinde Steam'e gönder
                            if presence_changed {
                                let (s_msg, g_msg) = build_presence(&current_games, &current_title, current_persona, hours);
                                status_msg = s_msg;
                                games_msg = g_msg;

                                if let Err(e) = connection.send(status_msg.clone()).await {
                                    logger::log_warn(&format!("[{}] Failed to send presence status: {}", username, e));
                                }
                                if let Err(e) = connection.send(games_msg.clone()).await {
                                    logger::log_warn(&format!("[{}] Connection lost while updating presence: {}. Reconnecting...", username, e));
                                    break;
                                }
                            }
                        }
                    }

                    // 8. Durdurma sinyali
                    res = stop_rx.changed() => {
                        if res.is_err() || *stop_rx.borrow() {
                            logger::log_info(&format!("[{}] Hour boosting stopped by user.", username));
                            let clear_msg = CMsgClientGamesPlayed::new();
                            let _ = connection.send(clear_msg).await;
                            let mut a = acc_for_task.lock().unwrap();
                            a.status = AccountStatus::Idle;
                            return;
                        }
                    }
                }
            }

            // Yeniden bağlanma
            if *stop_rx.borrow() || stop_rx.has_changed().is_err() {
                break;
            }
            logger::log_warn(&format!("[{}] Connection lost. Reconnecting in {}s (Attempt: {})...", username, reconnect_delay, reconnect_attempt + 1));
            {
                let mut a = acc_for_task.lock().unwrap();
                a.status = AccountStatus::Reconnecting {
                    attempt: reconnect_attempt + 1,
                    retry_in_secs: reconnect_delay,
                };
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(reconnect_delay)) => {}
                res = stop_rx.changed() => {
                    if res.is_err() || *stop_rx.borrow() {
                        break;
                    }
                }
            }
            reconnect_delay = (reconnect_delay * 2).min(60);
            reconnect_attempt += 1;
        }

        {
            let mut a = acc_for_task.lock().unwrap();
            if matches!(a.status, AccountStatus::Boosting | AccountStatus::Connecting | AccountStatus::AwaitingSteamGuard { .. } | AccountStatus::PausedForGame { .. } | AccountStatus::Reconnecting { .. }) {
                a.status = AccountStatus::Idle;
            }
        }
    });
}

pub fn submit_guard_code(account_id: u64, code: &str) {
    let clean = format!("{}\n", code.trim());
    let mut guard_stream = {
        let mut workers = get_workers().lock().unwrap();
        workers.get_mut(&account_id).and_then(|w| w.guard_tx.take())
    };

    if let Some(mut stream) = guard_stream.take() {
        get_runtime().spawn(async move {
            let _ = stream.write_all(clean.as_bytes()).await;
        });
    }
}

pub fn stop_boost(account_id: u64, account: Arc<Mutex<Account>>) {
    boost_stopped();
    {
        let workers = get_workers().lock().unwrap();
        if let Some(worker) = workers.get(&account_id) {
            let _ = worker.stop_tx.send(true);
            let _ = worker.cmd_tx.send(BoostCommand::Stop);
        }
    }
    {
        let mut a = account.lock().unwrap();
        a.status = AccountStatus::Idle;
    }
}

pub fn restart_boost(account_id: u64, account: Arc<Mutex<Account>>) {
    stop_boost(account_id, account.clone());
    get_runtime().spawn(async move {
        tokio::time::sleep(Duration::from_millis(600)).await;
        start_boost(account);
    });
}

async fn process_card_drop(
    username: String,
    my_steam_id: u64,
    source_appid: u32,
    asset_id: Option<u64>,
    games: Vec<GameEntry>,
) {
    let client = match crate::http_client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .timeout(Duration::from_secs(10))
        .build()
    {
        Ok(c) => c,
        Err(_) => crate::http_client::get_client().clone(),
    };

    // 1. Oyun Adını Belirle
    let mut game_name = games
        .iter()
        .find(|g| g.app_id == source_appid)
        .map(|g| g.name.clone());

    if game_name.is_none() && source_appid > 0 {
        let store_url = format!(
            "https://store.steampowered.com/api/appdetails?appids={}",
            source_appid
        );
        if let Ok(resp) = client.get(&store_url).send().await {
            if let Ok(json) = resp.json::<serde_json::Value>().await {
                if let Some(name) = json
                    .get(&source_appid.to_string())
                    .and_then(|v| v.get("data"))
                    .and_then(|d| d.get("name"))
                    .and_then(|n| n.as_str())
                {
                    game_name = Some(name.to_string());
                }
            }
        }
    }
    let game_name = game_name.unwrap_or_else(|| {
        if source_appid > 0 {
            format!("AppID {}", source_appid)
        } else {
            "Bilinmeyen Oyun".to_string()
        }
    });

    let mut card_name: Option<String> = None;
    let mut price_str: Option<String> = None;

    // 2. Kullanıcı Envanterinden sorgulamayı dene (asset_id mevcutsa)
    if let Some(aid) = asset_id {
        if my_steam_id > 0 {
            let inv_url = format!(
                "https://steamcommunity.com/inventory/{}/753/6?l=turkish&count=50",
                my_steam_id
            );
            if let Ok(resp) = client.get(&inv_url).send().await {
                if let Ok(json) = resp.json::<serde_json::Value>().await {
                    let aid_str = aid.to_string();
                    let class_id = json
                        .get("assets")
                        .and_then(|a| a.as_array())
                        .and_then(|arr| {
                            arr.iter().find(|item| {
                                item.get("assetid").and_then(|id| id.as_str()) == Some(&aid_str)
                            })
                        })
                        .and_then(|item| item.get("classid").and_then(|cid| cid.as_str()));

                    if let Some(cid) = class_id {
                        if let Some(descriptions) =
                            json.get("descriptions").and_then(|d| d.as_array())
                        {
                            if let Some(desc) = descriptions
                                .iter()
                                .find(|d| d.get("classid").and_then(|c| c.as_str()) == Some(cid))
                            {
                                if let Some(n) = desc.get("name").and_then(|n| n.as_str()) {
                                    card_name = Some(n.to_string());
                                }
                                if let Some(hash) =
                                    desc.get("market_hash_name").and_then(|h| h.as_str())
                                {
                                    if let Ok(price_url) = reqwest::Url::parse_with_params(
                                        "https://steamcommunity.com/market/priceoverview/",
                                        &[
                                            ("appid", "753"),
                                            ("currency", "1"),
                                            ("market_hash_name", hash),
                                        ],
                                    ) {
                                        if let Ok(p_resp) = client.get(price_url).send().await {
                                            if let Ok(p_json) =
                                                p_resp.json::<serde_json::Value>().await
                                            {
                                                if let Some(lowest) = p_json
                                                    .get("lowest_price")
                                                    .and_then(|p| p.as_str())
                                                {
                                                    price_str = Some(lowest.to_string());
                                                } else if let Some(med) = p_json
                                                    .get("median_price")
                                                    .and_then(|p| p.as_str())
                                                {
                                                    price_str = Some(med.to_string());
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Envanterden tespit edilemediyse Steam Pazarı aramasından kart ve pazar fiyatını al
    if (card_name.is_none() || price_str.is_none()) && source_appid > 0 {
        let market_url = format!(
            "https://steamcommunity.com/market/search/render/?query=&start=0&count=1&search_descriptions=0&sort_column=popular&sort_dir=desc&appid=753&category_753_Game%5B%5D=tag_app_{}&category_753_item_class%5B%5D=tag_item_class_2&norender=1",
            source_appid
        );
        if let Ok(resp) = client.get(&market_url).send().await {
            if let Ok(json) = resp.json::<serde_json::Value>().await {
                if let Some(results) = json.get("results").and_then(|r| r.as_array()) {
                    if let Some(first) = results.first() {
                        if card_name.is_none() {
                            if let Some(n) = first.get("name").and_then(|n| n.as_str()) {
                                card_name = Some(n.to_string());
                            }
                        }
                        if price_str.is_none() {
                            if let Some(p) = first.get("sell_price_text").and_then(|p| p.as_str()) {
                                price_str = Some(p.to_string());
                            } else if let Some(p) =
                                first.get("sale_price_text").and_then(|p| p.as_str())
                            {
                                price_str = Some(p.to_string());
                            }
                        }
                    }
                }
            }
        }
    }

    let final_card = card_name.unwrap_or_else(|| "Trading Card".to_string());
    let final_price = price_str.unwrap_or_else(|| "Not listed on market yet / Unknown".to_string());

    crate::inventory::record_card_drop(crate::inventory::CardDropEvent {
        timestamp: chrono::Local::now().format("%H:%M:%S").to_string(),
        username: username.clone(),
        game_name: game_name.clone(),
        card_name: final_card.clone(),
        market_price: final_price.clone(),
    });

    logger::log_success(&format!(
        "🃏 [CARD DROPPED!] [{}] 🎮 Game: {} | 💎 Card: {} | 💰 Steam Market Price: {}",
        username, game_name, final_card, final_price
    ));

    debug_log::log_packet(
        &username,
        PacketDirection::Inbound,
        "CMsgClientItemAnnouncements",
        &format!(
            "Card: {} ({}) | Price: {}",
            final_card, game_name, final_price
        ),
        PacketCategory::Economy,
    );

    let global_settings = crate::data::get_global_settings();

    // Update total_cards_earned on runtime account & optionally auto-send newly dropped cards/items to Main Account
    for arc in crate::telegram::get_runtime_accounts() {
        if let Ok(mut a) = arc.lock() {
            if (my_steam_id > 0 && a.steam_id == my_steam_id) || a.username == username {
                a.total_cards_earned += 1;
                break;
            }
        }
    }

    if global_settings.auto_send_drops_to_main || global_settings.auto_send_all_items_to_main {
        let all_items = global_settings.auto_send_all_items_to_main;
        let src_user = username.clone();
        tokio::spawn(async move {
            crate::inventory::trigger_auto_send_to_main(my_steam_id, src_user, all_items).await;
        });
    }

    if global_settings.telegram_notify_cards {
        let total_profit_str = crate::telegram::get_runtime_accounts()
            .iter()
            .filter_map(|arc| arc.lock().ok())
            .find(|a| (my_steam_id > 0 && a.steam_id == my_steam_id) || a.username == username)
            .map(|a| format!("${:.2}", a.total_net_earned.max(0.0)))
            .unwrap_or_else(|| "$0.00".to_string());
        let tpl = if global_settings.telegram_card_template.trim().is_empty() {
            "🃏 *[Trading Card Dropped!]* [{account}]\n🎮 *Game:* {game}\n💎 *Card:* {card}\n💰 *Market Price:* {price}"
        } else {
            global_settings.telegram_card_template.as_str()
        };
        let msg = crate::data::format_notification_template(
            tpl,
            &username,
            &game_name,
            &final_card,
            &final_price,
            &total_profit_str,
        );
        crate::telegram::send_telegram_alert(&msg);
    }
}

#[cfg(test)]
mod tests {
    use super::is_within_schedule;

    #[test]
    fn test_schedule_windows() {
        assert!(is_within_schedule(2, 9, 5));
        assert!(!is_within_schedule(2, 9, 10));
        // Wrap-around midnight window 22:00..06:00
        assert!(is_within_schedule(22, 6, 23));
        assert!(is_within_schedule(22, 6, 3));
        assert!(!is_within_schedule(22, 6, 12));
        // Equal hours mean 24h active
        assert!(is_within_schedule(0, 0, 15));
    }
}
