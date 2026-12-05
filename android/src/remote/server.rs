//! TLS listener and request dispatcher for the remote protocol.

use std::net::Ipv4Addr;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use tokio_rustls::TlsAcceptor;

use super::{protocol, schema, state};
use crate::service;
use supbooster_core::data::{AppSettings, GameEntry, PersonaState};
use supbooster_core::logger;

struct Auth {
    device_id: String,
    name: String,
    scopes: Vec<String>,
    trusted: bool,
}

pub async fn run(
    port: u16,
    acceptor: TlsAcceptor,
    fingerprint: String,
    tx: broadcast::Sender<u64>,
) {
    let generation = state::generation();
    let mut shutdown = tx.subscribe();

    let listener = loop {
        if !state::is_enabled() || state::generation() != generation {
            return;
        }
        match TcpListener::bind(("0.0.0.0", port)).await {
            Ok(listener) => break listener,
            Err(error) => {
                state::set_error(Some(format!("bind 0.0.0.0:{port}: {error}")));
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                    _ = shutdown.recv() => {
                        if !state::is_enabled() || state::generation() != generation {
                            return;
                        }
                    }
                }
            }
        }
    };

    state::set_error(None);
    state::set_running(true);
    state::set_lan_addrs(collect_lan_addrs(port));
    // Give the user a code to read immediately after enabling the feature.
    if state::pair_code().is_none() {
        state::rotate_pair_code();
    }
    logger::log_info(&format!("Remote server listening on 0.0.0.0:{port}"));

    let mut connections = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            _ = shutdown.recv() => break,
            _ = connections.join_next(), if !connections.is_empty() => {}
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, peer)) => {
                        let acceptor = acceptor.clone();
                        let fingerprint = fingerprint.clone();
                        let conn_shutdown = tx.subscribe();
                        let connection_generation = generation;
                        connections.spawn(async move {
                            if let Err(error) = handle_connection(
                                stream,
                                peer,
                                acceptor,
                                &fingerprint,
                                conn_shutdown,
                                connection_generation,
                            ).await {
                                log::debug!("remote connection closed: {error}");
                            }
                        });
                    }
                    Err(error) => {
                        state::set_error(Some(format!("accept: {error}")));
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            }
        }
    }

    connections.abort_all();
    drop(listener);
    state::set_running(false);
    state::set_lan_addrs(Vec::new());
    logger::log_info("Remote server stopped");
}

async fn handle_connection(
    stream: TcpStream,
    _peer: std::net::SocketAddr,
    acceptor: TlsAcceptor,
    fingerprint: &str,
    mut shutdown: broadcast::Receiver<u64>,
    generation: u64,
) -> Result<(), String> {
    let mut tls = tokio::select! {
        _ = shutdown.recv() => return Ok(()),
        result = tokio::time::timeout(Duration::from_secs(15), acceptor.accept(stream)) => {
            match result {
                Ok(Ok(stream)) => stream,
                Ok(Err(error)) => return Err(format!("TLS handshake: {error}")),
                Err(_) => return Err("TLS handshake timed out".to_string()),
            }
        }
    };

    let mut auth: Option<Auth> = None;

    loop {
        if state::generation() != generation {
            break;
        }
        let frame = tokio::select! {
            _ = shutdown.recv() => break,
            frame = protocol::read_frame(&mut tls) => frame,
        };
        let value = match frame {
            Ok(Some(value)) => value,
            Ok(None) => break,
            Err(error) => return Err(error),
        };

        let request: protocol::ClientFrame = match serde_json::from_value(value) {
            Ok(request) => request,
            Err(error) => {
                let response = protocol::ServerFrame::err(
                    Value::Null,
                    protocol::ErrorBody::new("invalid", error.to_string()),
                );
                write_response(&mut tls, &response).await?;
                continue;
            }
        };

        if request.kind.as_deref() == Some("event") {
            continue;
        }
        let id = request.id.clone();
        let response = if request.method == "hello" {
            match hello(&request.params, fingerprint) {
                Ok((result, new_auth)) => {
                    auth = Some(new_auth);
                    protocol::ServerFrame::ok(id, result)
                }
                Err(error) => protocol::ServerFrame::err(id, error),
            }
        } else if auth.is_none() {
            protocol::ServerFrame::err(
                id,
                protocol::ErrorBody::new("auth", "Send hello before any other request."),
            )
        } else {
            let auth = auth.as_ref().unwrap();
            match dispatch(&request.method, &request.params, auth) {
                Ok(result) => protocol::ServerFrame::ok(id, result),
                Err(error) => protocol::ServerFrame::err(id, error),
            }
        };

        write_response(&mut tls, &response).await?;
    }

    Ok(())
}

async fn write_response<W>(writer: &mut W, response: &protocol::ServerFrame) -> Result<(), String>
where
    W: tokio::io::AsyncWrite + Unpin,
{
    let value =
        serde_json::to_value(response).map_err(|error| format!("encode response: {error}"))?;
    protocol::write_frame(writer, &value).await
}

fn hello(params: &Value, fingerprint: &str) -> Result<(Value, Auth), protocol::ErrorBody> {
    let proto = params.get("proto").and_then(Value::as_u64).unwrap_or(1);
    if proto != 1 {
        return Err(protocol::ErrorBody::new(
            "proto",
            format!("Unsupported protocol version {proto}; this server speaks v1."),
        ));
    }

    let token = params.get("token").and_then(Value::as_str).unwrap_or("");
    if !token.is_empty() {
        let device = state::find_by_token(token).ok_or_else(|| {
            protocol::ErrorBody::new("auth", "Unknown device token. Pair this PC again.")
        })?;
        state::touch_device(&device.id);
        let auth = Auth {
            device_id: device.id,
            name: device.name,
            scopes: device.scopes,
            trusted: device.trusted,
        };
        let result = hello_result(&auth, fingerprint, None);
        return Ok((result, auth));
    }

    let code = params
        .get("pair_code")
        .and_then(Value::as_str)
        .unwrap_or("");
    if code.is_empty() {
        return Err(protocol::ErrorBody::new(
            "pairing_required",
            "Open Mobile Connection on the phone and enter the pairing code.",
        ));
    }
    state::verify_pair_code(code)
        .map_err(|(code, message)| protocol::ErrorBody::new(code, message))?;

    let device_id = params
        .get("device_id")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("pc-{}", state::random_hex(8)));
    let name = params
        .get("client_name")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .or_else(|| params.get("client").and_then(Value::as_str))
        .unwrap_or("PC")
        .to_string();

    let token = state::random_hex(32);
    let scopes = vec![
        "read".to_string(),
        "settings".to_string(),
        "accounts".to_string(),
        "full".to_string(),
    ];
    let device = state::upsert_device(&device_id, &name, &token, scopes.clone());
    // Burn the code and immediately offer a fresh one for the next device.
    state::rotate_pair_code();

    let auth = Auth {
        device_id: device.id,
        name,
        scopes,
        trusted: device.trusted,
    };
    let result = hello_result(&auth, fingerprint, Some(token));
    logger::log_info(&format!("Remote device paired: {}", auth.name));
    Ok((result, auth))
}

fn hello_result(auth: &Auth, fingerprint: &str, token: Option<String>) -> Value {
    let mut result = json!({
        "server": {
            "name": "SupBoost Android",
            "version": env!("CARGO_PKG_VERSION"),
            "platform": "android",
            "device_id": state::server_id(),
        },
        "client": {
            "device_id": auth.device_id,
            "name": auth.name,
            "trusted": auth.trusted,
        },
        "scopes": auth.scopes,
        "settings_rev": crate::remote::settings_rev(),
        "cert_fingerprint": fingerprint,
    });
    if let Some(token) = token {
        result["token"] = Value::String(token);
    }
    result
}

fn require(auth: &Auth, scope: &str) -> Result<(), protocol::ErrorBody> {
    if auth
        .scopes
        .iter()
        .any(|value| value == "full" || value == scope)
    {
        Ok(())
    } else {
        Err(protocol::ErrorBody::new(
            "denied",
            format!("This device does not have the '{scope}' scope."),
        ))
    }
}

fn dispatch(method: &str, params: &Value, auth: &Auth) -> Result<Value, protocol::ErrorBody> {
    match method {
        "ping" => Ok(json!({"pong": true, "time": now_unix()})),

        "status.get" => {
            require(auth, "read")?;
            Ok(status_payload())
        }
        "accounts.list" => {
            require(auth, "read")?;
            let views = service::account_views();
            Ok(json!({ "accounts": accounts_brief(&views) }))
        }
        "accounts.detail" => {
            require(auth, "read")?;
            let id = id_param(params)?;
            account_detail_payload(id)
        }
        "accounts.transfer" => {
            // Exports Steam session tokens (never passwords) so a paired
            // device can import the accounts. Restricted to full-scope peers.
            require(auth, "full")?;
            let id = params.get("id").and_then(Value::as_u64);
            let result = service::accounts_transfer(id);
            audit(auth, method, params);
            Ok(result)
        }
        "accounts.drops" => {
            require(auth, "read")?;
            let steam_id = params.get("steam_id").and_then(Value::as_u64).unwrap_or(0);
            let drops = supbooster_core::inventory::get_cached_active_drops(steam_id);
            Ok(serde_json::to_value(drops).unwrap_or_else(|_| json!([])))
        }
        "accounts.inventory" => {
            require(auth, "read")?;
            let steam_id = params.get("steam_id").and_then(Value::as_u64).unwrap_or(0);
            let items = supbooster_core::inventory::get_cached_detailed_inventory(steam_id);
            Ok(json!({ "items": serde_json::to_value(items).unwrap_or_else(|_| json!([])) }))
        }
        "accounts.action" => {
            require(auth, "accounts")?;
            let id = id_param(params)?;
            let action = params
                .get("action")
                .and_then(Value::as_str)
                .ok_or_else(|| protocol::ErrorBody::new("invalid", "action is required"))?;
            let outcome = match action {
                "start" => service::start_account(id),
                "stop" => service::stop_account(id),
                "restart" => service::restart_account(id),
                other => {
                    return Err(protocol::ErrorBody::new(
                        "invalid",
                        format!("Unknown action '{other}'"),
                    ))
                }
            };
            outcome.map_err(|error| protocol::ErrorBody::new("internal", error))?;
            audit(auth, method, params);
            Ok(json!({"ok": true}))
        }
        "accounts.guard" => {
            require(auth, "accounts")?;
            let id = id_param(params)?;
            let code = params.get("code").and_then(Value::as_str).unwrap_or("");
            service::submit_guard(id, code)
                .map_err(|error| protocol::ErrorBody::new("invalid", error))?;
            audit(auth, method, params);
            Ok(json!({"ok": true}))
        }
        "accounts.add" => {
            require(auth, "accounts")?;
            let result = accounts_add(params)?;
            audit(auth, method, params);
            Ok(result)
        }
        "accounts.update" => {
            require(auth, "accounts")?;
            let result = accounts_update(params)?;
            audit(auth, method, params);
            Ok(result)
        }
        "accounts.delete" => {
            require(auth, "full")?;
            let id = id_param(params)?;
            require_confirm(params, "Deleting an account")?;
            service::delete_account(id)
                .map_err(|error| protocol::ErrorBody::new("internal", error))?;
            audit(auth, method, params);
            Ok(json!({"ok": true}))
        }
        "accounts.health" => {
            require(auth, "accounts")?;
            let id = id_param(params)?;
            service::refresh_account_health(id)
                .map_err(|error| protocol::ErrorBody::new("internal", error))?;
            Ok(json!({"ok": true}))
        }
        "accounts.refresh_games" => {
            require(auth, "accounts")?;
            let id = id_param(params)?;
            service::refresh_owned_games(id);
            Ok(json!({"ok": true}))
        }
        "accounts.refresh_inventory" => {
            require(auth, "accounts")?;
            let id = id_param(params)?;
            service::refresh_account_inventory(id);
            Ok(json!({"ok": true}))
        }

        "inventory.sell_duplicates" => {
            require(auth, "accounts")?;
            let id = id_param(params)?;
            require_confirm(params, "Selling duplicate cards")?;
            let sold = service::sell_duplicate_cards(id)
                .map_err(|error| protocol::ErrorBody::new("internal", error))?;
            audit(auth, method, params);
            Ok(json!({"sold": sold}))
        }
        "inventory.smart_auto_sell" => {
            require(auth, "accounts")?;
            let id = id_param(params)?;
            service::smart_auto_sell(id)
                .map_err(|error| protocol::ErrorBody::new("internal", error))?;
            audit(auth, method, params);
            Ok(json!({"ok": true}))
        }
        "market.load" => {
            require(auth, "accounts")?;
            let id = id_param(params)?;
            service::load_market_listings(id);
            Ok(json!({"ok": true}))
        }
        "market.listings" => {
            require(auth, "read")?;
            let (listings, message, busy) = service::market_listings();
            let items = listings
                .iter()
                .map(|listing| {
                    json!({
                        "listing_id": listing.listing_id,
                        "name": listing.name,
                        "price": listing.price,
                        "lowest": listing.lowest,
                    })
                })
                .collect::<Vec<_>>();
            Ok(json!({"listings": items, "message": message, "busy": busy}))
        }
        "market.cancel" => {
            require(auth, "accounts")?;
            let id = id_param(params)?;
            let listing_id = params
                .get("listing_id")
                .and_then(Value::as_str)
                .ok_or_else(|| protocol::ErrorBody::new("invalid", "listing_id is required"))?
                .to_string();
            require_confirm(params, "Cancelling a market listing")?;
            service::cancel_market_listing(id, listing_id);
            audit(auth, method, params);
            Ok(json!({"ok": true}))
        }

        "trade.request_url" => {
            require(auth, "accounts")?;
            let id = id_param(params)?;
            service::request_trade_url(id);
            Ok(json!({"ok": true}))
        }
        "trade.url_result" => {
            require(auth, "read")?;
            Ok(match service::take_trade_url_result() {
                Some((ok, message)) => json!({"ready": true, "ok": ok, "message": message}),
                None => json!({"ready": false}),
            })
        }
        "trade.results" => {
            require(auth, "read")?;
            let (results, busy) = service::trade_results();
            let items = results
                .iter()
                .map(|result| {
                    json!({
                        "source": result.source,
                        "target": result.target,
                        "item_count": result.item_count,
                        "status": result.status,
                        "message": result.message,
                    })
                })
                .collect::<Vec<_>>();
            Ok(json!({"results": items, "busy": busy}))
        }
        "trade.accept_gifts" => {
            require(auth, "accounts")?;
            let id = id_param(params)?;
            service::accept_gifts(id)
                .map_err(|error| protocol::ErrorBody::new("internal", error))?;
            audit(auth, method, params);
            Ok(json!({"ok": true}))
        }
        "free_games.claim" => {
            require(auth, "accounts")?;
            service::claim_free_games();
            Ok(json!({"ok": true}))
        }
        "discovery.complete" => {
            require(auth, "accounts")?;
            let id = id_param(params)?;
            service::complete_discovery(id)
                .map_err(|error| protocol::ErrorBody::new("internal", error))?;
            Ok(json!({"ok": true}))
        }

        "settings.schema" => {
            require(auth, "settings")?;
            let settings = service::ui_settings();
            Ok(schema::build(&settings))
        }
        "settings.get" => {
            require(auth, "settings")?;
            let settings = service::ui_settings();
            let mut values = serde_json::to_value(&settings)
                .map_err(|error| protocol::ErrorBody::new("internal", error.to_string()))?;
            schema::mask_secrets(&mut values);
            Ok(json!({"rev": crate::remote::settings_rev(), "values": values}))
        }
        "settings.put" => {
            require(auth, "settings")?;
            let result = settings_put(params)?;
            audit(auth, method, params);
            Ok(result)
        }

        "logs.tail" => {
            require(auth, "read")?;
            let limit = params
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(200)
                .clamp(1, 1000) as usize;
            let lines = service::log_lines(limit)
                .into_iter()
                .map(|(level, message)| json!({"level": level, "message": message}))
                .collect::<Vec<_>>();
            Ok(json!({ "lines": lines }))
        }

        "drops.scan" => {
            require(auth, "accounts")?;
            service::scan_active_drops();
            Ok(json!({"ok": true}))
        }
        "inventory.refresh" => {
            require(auth, "accounts")?;
            service::refresh_inventories();
            Ok(json!({"ok": true}))
        }

        "system.info" => {
            require(auth, "read")?;
            Ok(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "remote_version": 1,
                "platform": "android",
                "server_id": state::server_id(),
                "port": state::port(),
                "uptime_secs": state::uptime_secs(),
                "running": state::RUNNING.load(std::sync::atomic::Ordering::SeqCst),
                "cert_fingerprint": state::fingerprint(),
            }))
        }
        "system.restart" => {
            require(auth, "full")?;
            service::restart();
            audit(auth, method, params);
            Ok(json!({"ok": true}))
        }
        "system.pair_code" => {
            require(auth, "settings")?;
            Ok(json!({"pair_code": state::rotate_pair_code()}))
        }
        "system.revoke" => {
            require(auth, "full")?;
            let id = params.get("id").and_then(Value::as_str).unwrap_or("");
            state::remove_device(id);
            audit(auth, method, params);
            Ok(json!({"ok": true}))
        }
        "system.trust" => {
            require(auth, "full")?;
            let id = params.get("id").and_then(Value::as_str).unwrap_or("");
            let trusted = params
                .get("trusted")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            state::set_trusted(id, trusted);
            Ok(json!({"ok": true}))
        }

        other => Err(protocol::ErrorBody::new(
            "not_found",
            format!("Unknown method '{other}'"),
        )),
    }
}

fn status_payload() -> Value {
    let views = service::account_views();
    let mut boosting = 0_u64;
    let mut connecting = 0_u64;
    let mut guard = 0_u64;
    let mut reconnecting = 0_u64;
    let mut paused = 0_u64;
    let mut errors = 0_u64;
    let mut idle = 0_u64;
    for view in &views {
        let status = view.status.to_lowercase();
        if status.contains("guard") {
            guard += 1;
        } else if status.contains("boosting") {
            boosting += 1;
        } else if status.contains("yeniden") || status.contains("reconnect") {
            reconnecting += 1;
        } else if status.contains("oyunda") || status.contains("paused") {
            paused += 1;
        } else if status.contains("hata") || status.contains("error") {
            errors += 1;
        } else if status.contains("bağlan")
            || status.contains("baglan")
            || status.contains("connect")
        {
            connecting += 1;
        } else {
            idle += 1;
        }
    }
    let text = service::status();
    json!({
        "running": text != "durduruldu",
        "status_text": text,
        "boosting": boosting,
        "total": views.len(),
        "connecting": connecting,
        "guard": guard,
        "reconnecting": reconnecting,
        "paused": paused,
        "errors": errors,
        "idle": idle,
        "settings_rev": crate::remote::settings_rev(),
        "uptime_secs": state::uptime_secs(),
        "accounts": accounts_brief(&views),
    })
}

fn accounts_brief(views: &[service::AccountView]) -> Vec<Value> {
    views
        .iter()
        .map(|view| {
            json!({
                "id": view.id,
                "username": view.username,
                "steam_id": view.steam_id,
                "status": view.status,
                "hours_boosted": view.hours_boosted,
                "items": {
                    "total": view.total_items,
                    "cards": view.card_count,
                    "cs2": view.cs2_items,
                    "tf2": view.tf2_items,
                },
                "persona_name": view.persona_name,
                "avatar_url": view.avatar_url,
                "vac_banned": view.vac_banned,
                "trade_banned": view.trade_banned,
                "limited": view.limited_account,
                "has_2fa": view.has_2fa,
                "has_identity_secret": view.has_identity_secret,
                "total_cards_earned": view.total_cards_earned,
                "total_items_sold": view.total_items_sold,
                "total_gross_earned": view.total_gross_earned,
                "total_net_earned": view.total_net_earned,
            })
        })
        .collect()
}

fn games_json(games: &[GameEntry]) -> Vec<Value> {
    games
        .iter()
        .map(|game| json!({"app_id": game.app_id, "name": game.name}))
        .collect()
}

fn account_detail_payload(id: u64) -> Result<Value, protocol::ErrorBody> {
    let detail = service::account_detail(id)
        .ok_or_else(|| protocol::ErrorBody::new("not_found", "Account not found"))?;
    Ok(json!({
        "id": id,
        "steam_id": detail.steam_id,
        "username": detail.username,
        "status": detail.status,
        "hours_boosted": detail.hours_boosted,
        "custom_title": detail.custom_title,
        "persona_state": format!("{:?}", detail.persona_state),
        "games": games_json(&detail.games),
        "owned_games": games_json(&detail.owned_games),
        "proxy": detail.proxy,
        "backup_proxy": detail.backup_proxy,
        "preset_enabled": detail.preset_enabled,
        "preset_games": games_json(&detail.preset_games),
        "preset_start_hour": detail.preset_start_hour,
        "preset_end_hour": detail.preset_end_hour,
        "vac_banned": detail.vac_banned,
        "trade_banned": detail.trade_banned,
        "limited": detail.limited_account,
        "health_last_checked": detail.health_last_checked,
        "has_2fa": detail.shared_secret_present || detail.refresh_token_present,
        "has_identity_secret": detail.identity_secret_present,
        "afk_reply_custom": detail.afk_reply_custom,
        "persona_name": detail.persona_name,
        "avatar_url": detail.avatar_url,
        "total_cards_earned": detail.total_cards_earned,
        "total_items_sold": detail.total_items_sold,
        "total_gross_earned": detail.total_gross_earned,
        "total_net_earned": detail.total_net_earned,
    }))
}

fn parse_games(value: Option<&Value>) -> Vec<GameEntry> {
    let Some(Value::Array(items)) = value else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            if let Some(object) = item.as_object() {
                let app_id = object.get("app_id").and_then(Value::as_u64).unwrap_or(0) as u32;
                if app_id == 0 {
                    return None;
                }
                let name = object
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                Some(GameEntry::new(app_id, name))
            } else {
                item.as_u64()
                    .filter(|app_id| *app_id > 0)
                    .map(|app_id| GameEntry::new(app_id as u32, String::new()))
            }
        })
        .collect()
}

fn parse_persona(value: &str) -> PersonaState {
    match value.to_ascii_lowercase().as_str() {
        "invisible" => PersonaState::Invisible,
        "away" => PersonaState::Away,
        "busy" => PersonaState::Busy,
        _ => PersonaState::Online,
    }
}

fn accounts_add(params: &Value) -> Result<Value, protocol::ErrorBody> {
    let merge = params
        .get("merge")
        .and_then(Value::as_str)
        .unwrap_or("skip");
    let entries = params
        .get("accounts")
        .and_then(Value::as_array)
        .ok_or_else(|| protocol::ErrorBody::new("invalid", "accounts[] is required"))?;

    let mut added = 0_u64;
    let mut skipped = 0_u64;
    let mut errors: Vec<Value> = Vec::new();

    for entry in entries {
        let username = entry
            .get("username")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if username.is_empty() {
            errors.push(json!({"username": "", "error": "missing username"}));
            continue;
        }

        let existing = service::account_views()
            .into_iter()
            .find(|view| view.username.eq_ignore_ascii_case(&username));
        if let Some(existing) = existing {
            if merge != "replace" {
                skipped += 1;
                continue;
            }
            if let Err(error) = service::delete_account(existing.id) {
                errors.push(json!({"username": username, "error": error}));
                continue;
            }
        }

        let password = entry.get("password").and_then(Value::as_str).unwrap_or("");
        let shared_secret = entry
            .get("shared_secret")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(str::to_string);
        let custom_title = entry
            .get("custom_title")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(str::to_string);

        match service::add_account(&username, password, shared_secret, custom_title.clone()) {
            Ok(id) => {
                let games = parse_games(entry.get("games"));
                let preset_games = parse_games(entry.get("preset_games"));
                let proxy = entry
                    .get("proxy")
                    .and_then(Value::as_str)
                    .filter(|value| !value.trim().is_empty())
                    .map(str::to_string);
                let backup_proxy = entry
                    .get("backup_proxy")
                    .and_then(Value::as_str)
                    .filter(|value| !value.trim().is_empty())
                    .map(str::to_string);
                let preset_enabled = entry
                    .get("preset_enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let preset_start = entry
                    .get("preset_start_hour")
                    .and_then(Value::as_u64)
                    .unwrap_or(22) as u8;
                let preset_end = entry
                    .get("preset_end_hour")
                    .and_then(Value::as_u64)
                    .unwrap_or(6) as u8;

                if proxy.is_some()
                    || backup_proxy.is_some()
                    || preset_enabled
                    || !preset_games.is_empty()
                {
                    if let Err(error) = service::save_account_extra(
                        id,
                        proxy,
                        backup_proxy,
                        preset_enabled,
                        preset_games,
                        preset_start,
                        preset_end,
                    ) {
                        errors.push(json!({"username": username, "error": error}));
                    }
                }
                if !games.is_empty() {
                    if let Err(error) = service::save_account_presence(
                        id,
                        custom_title.unwrap_or_default(),
                        PersonaState::Online,
                        games,
                    ) {
                        errors.push(json!({"username": username, "error": error}));
                    }
                }
                added += 1;
            }
            Err(error) => errors.push(json!({"username": username, "error": error})),
        }
    }

    Ok(json!({"added": added, "skipped": skipped, "errors": errors}))
}

fn accounts_update(params: &Value) -> Result<Value, protocol::ErrorBody> {
    let id = id_param(params)?;
    let detail = service::account_detail(id)
        .ok_or_else(|| protocol::ErrorBody::new("not_found", "Account not found"))?;

    let custom_title = params
        .get("custom_title")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| detail.custom_title.clone());
    let persona_state = params
        .get("persona_state")
        .and_then(Value::as_str)
        .map(parse_persona)
        .unwrap_or(detail.persona_state);
    let games = if params.get("games").is_some() {
        parse_games(params.get("games"))
    } else {
        detail.games.clone()
    };
    service::save_account_presence(id, custom_title, persona_state, games)
        .map_err(|error| protocol::ErrorBody::new("internal", error))?;

    let has_extra = [
        "proxy",
        "backup_proxy",
        "preset_enabled",
        "preset_games",
        "preset_start_hour",
        "preset_end_hour",
    ]
    .iter()
    .any(|key| params.get(*key).is_some());

    if has_extra {
        let proxy = params
            .get("proxy")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| detail.proxy.clone());
        let backup_proxy = params
            .get("backup_proxy")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| detail.backup_proxy.clone());
        let preset_enabled = params
            .get("preset_enabled")
            .and_then(Value::as_bool)
            .unwrap_or(detail.preset_enabled);
        let preset_games = if params.get("preset_games").is_some() {
            parse_games(params.get("preset_games"))
        } else {
            detail.preset_games.clone()
        };
        let start = params
            .get("preset_start_hour")
            .and_then(Value::as_u64)
            .unwrap_or(detail.preset_start_hour as u64) as u8;
        let end = params
            .get("preset_end_hour")
            .and_then(Value::as_u64)
            .unwrap_or(detail.preset_end_hour as u64) as u8;
        let to_option = |value: String| {
            if value.trim().is_empty() {
                None
            } else {
                Some(value)
            }
        };
        service::save_account_extra(
            id,
            to_option(proxy),
            to_option(backup_proxy),
            preset_enabled,
            preset_games,
            start,
            end,
        )
        .map_err(|error| protocol::ErrorBody::new("internal", error))?;
    }

    Ok(json!({"ok": true}))
}

fn settings_put(params: &Value) -> Result<Value, protocol::ErrorBody> {
    let values = params
        .get("values")
        .and_then(Value::as_object)
        .ok_or_else(|| protocol::ErrorBody::new("invalid", "values{} is required"))?;
    let requested_rev = params.get("rev").and_then(Value::as_u64).unwrap_or(0);
    let current_rev = crate::remote::settings_rev();
    if requested_rev != 0 && requested_rev != current_rev {
        return Err(protocol::ErrorBody::new(
            "conflict",
            format!("Settings changed on the phone (rev {current_rev}, PC sent {requested_rev}). Reload and retry."),
        ));
    }

    let current: AppSettings = service::ui_settings();
    let mut snapshot = serde_json::to_value(&current)
        .map_err(|error| protocol::ErrorBody::new("internal", error.to_string()))?;
    let object = snapshot.as_object_mut().ok_or_else(|| {
        protocol::ErrorBody::new("internal", "settings did not serialise to an object")
    })?;

    for (key, value) in values {
        if !object.contains_key(key) {
            continue;
        }
        if schema::is_secret(key) && value.as_str() == Some("********") {
            continue;
        }
        object.insert(key.clone(), value.clone());
    }

    let updated: AppSettings = serde_json::from_value(snapshot).map_err(|error| {
        protocol::ErrorBody::new("invalid", format!("This value is not valid: {error}"))
    })?;
    service::save_ui_settings(&updated)
        .map_err(|error| protocol::ErrorBody::new("internal", error))?;
    Ok(json!({"rev": crate::remote::settings_rev()}))
}

fn id_param(params: &Value) -> Result<u64, protocol::ErrorBody> {
    params
        .get("id")
        .and_then(Value::as_u64)
        .ok_or_else(|| protocol::ErrorBody::new("invalid", "numeric id is required"))
}

fn require_confirm(params: &Value, action: &str) -> Result<(), protocol::ErrorBody> {
    if params
        .get("confirm")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        Ok(())
    } else {
        Err(protocol::ErrorBody::new(
            "denied",
            format!("{action} requires confirm=true."),
        ))
    }
}

fn audit(auth: &Auth, method: &str, params: &Value) {
    let summary = params
        .get("action")
        .and_then(Value::as_str)
        .or_else(|| params.get("id").and_then(Value::as_str))
        .map(|value| format!(" ({value})"))
        .unwrap_or_default();
    logger::log_info(&format!(
        "Remote action: {} ({}) -> {method}{summary}",
        auth.name, auth.device_id
    ));
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_secs())
        .unwrap_or(0)
}

fn collect_lan_addrs(port: u16) -> Vec<String> {
    let mut addresses = Vec::new();
    if let Ok(interfaces) = if_addrs::get_if_addrs() {
        for interface in interfaces {
            if interface.addr.is_loopback() {
                continue;
            }
            if let if_addrs::IfAddr::V4(v4) = interface.addr {
                let ip: Ipv4Addr = v4.ip;
                if ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() {
                    continue;
                }
                let octets = ip.octets();
                let tailscale = octets[0] == 100 && (64..=127).contains(&octets[1]);
                let entry = if tailscale {
                    format!("{ip}:{port} (Tailscale)")
                } else {
                    format!("{ip}:{port}")
                };
                if !addresses.contains(&entry) {
                    addresses.push(entry);
                }
            }
        }
    }
    addresses
}
