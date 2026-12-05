//! Background worker and protocol session for the phone -> PC client.

use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{ReadHalf, WriteHalf};

use crate::remote::protocol;

use super::tls::{self, TlsStream};
use super::{PcCommand, PcError, PcEvent, ServerInfo};

const PROTO_VERSION: u64 = 1;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(25);

pub struct ConnectedInfo {
    pub fingerprint: String,
    pub token: Option<String>,
    pub server: ServerInfo,
    pub scopes: Vec<String>,
    pub settings_rev: Option<u64>,
}

pub struct Session {
    reader: ReadHalf<TlsStream>,
    writer: WriteHalf<TlsStream>,
    next_id: u64,
}

impl Session {
    async fn request(&mut self, method: &str, params: &Value) -> Result<Value, PcError> {
        let id = if method == "hello" { 0 } else { self.next_id };
        if method != "hello" {
            self.next_id = self.next_id.wrapping_add(1);
        }
        self.request_with_id(id, method, params).await
    }

    async fn request_with_id(
        &mut self,
        id: u64,
        method: &str,
        params: &Value,
    ) -> Result<Value, PcError> {
        let message = json!({
            "id": id,
            "type": "request",
            "method": method,
            "params": params,
        });
        tokio::time::timeout(
            REQUEST_TIMEOUT,
            protocol::write_frame(&mut self.writer, &message),
        )
        .await
        .map_err(|_| PcError::new("timeout", format!("Sending {method} timed out")))?
        .map_err(|e| PcError::new("io", format!("Sending {method} failed: {e}")))?;

        loop {
            let value =
                tokio::time::timeout(REQUEST_TIMEOUT, protocol::read_frame(&mut self.reader))
                    .await
                    .map_err(|_| {
                        PcError::new("timeout", format!("Waiting for {method} timed out"))
                    })?
                    .map_err(|e| PcError::new("closed", format!("Connection closed: {e}")))?
                    .ok_or_else(|| PcError::new("closed", "Connection closed by the PC"))?;

            if value.get("type").and_then(Value::as_str) != Some("response") {
                continue;
            }
            if value.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if value.get("ok").and_then(Value::as_bool).unwrap_or(false) {
                return Ok(value.get("result").cloned().unwrap_or(Value::Null));
            }

            let error = value.get("error").cloned().unwrap_or(Value::Null);
            let code = error
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("internal");
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Request failed");
            return Err(PcError::new(code, message));
        }
    }
}

async fn probe(host: &str, port: u16) -> Result<String, PcError> {
    let (stream, fingerprint) = tls::connect(host, port, None).await?;
    drop(stream);
    Ok(fingerprint)
}

async fn establish(
    host: &str,
    port: u16,
    fingerprint: Option<String>,
    token: Option<String>,
    pair_code: Option<String>,
    client_name: &str,
) -> Result<(Session, ConnectedInfo), PcError> {
    let (stream, fingerprint) = tls::connect(host, port, fingerprint).await?;
    let (reader, writer) = tokio::io::split(stream);
    let mut session = Session {
        reader,
        writer,
        next_id: 1,
    };

    let mut params = json!({
        "proto": PROTO_VERSION,
        "client": "SupBoost Android",
        "client_version": env!("CARGO_PKG_VERSION"),
        "device_id": super::phone_device_id(),
    });
    if let Some(token) = token.as_deref().filter(|token| !token.is_empty()) {
        params["token"] = json!(token);
    } else {
        params["client_name"] = json!(client_name);
        if let Some(code) = pair_code.as_deref().filter(|code| !code.is_empty()) {
            params["pair_code"] = json!(code);
        }
    }

    let result = session.request_with_id(0, "hello", &params).await?;
    let server_json = result.get("server").cloned().unwrap_or(Value::Null);
    let server = ServerInfo {
        name: field_str(&server_json, "name").unwrap_or_else(|| "SupBoost PC".to_string()),
        version: field_str(&server_json, "version").unwrap_or_default(),
        platform: field_str(&server_json, "platform").unwrap_or_default(),
        device_id: field_str(&server_json, "device_id").unwrap_or_default(),
    };
    let token = result
        .get("token")
        .and_then(Value::as_str)
        .map(str::to_string);
    let scopes = result
        .get("scopes")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let settings_rev = result.get("settings_rev").and_then(Value::as_u64);

    Ok((
        session,
        ConnectedInfo {
            fingerprint,
            token,
            server,
            scopes,
            settings_rev,
        },
    ))
}

fn field_str(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

pub fn worker(cmd_rx: Receiver<PcCommand>, evt_tx: Sender<PcEvent>, ctx: egui::Context) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            let _ = evt_tx.send(PcEvent::Info(format!("Remote runtime failed: {e}")));
            return;
        }
    };

    let mut session: Option<Session> = None;

    while let Ok(command) = cmd_rx.recv() {
        match command {
            PcCommand::Probe { host, port } => match runtime.block_on(probe(&host, port)) {
                Ok(fingerprint) => {
                    let _ = evt_tx.send(PcEvent::ProbeOk { fingerprint });
                }
                Err(error) => {
                    let _ = evt_tx.send(PcEvent::Failed {
                        method: "probe".to_string(),
                        error,
                    });
                }
            },
            PcCommand::Connect {
                tag,
                host,
                port,
                fingerprint,
                token,
                pair_code,
                client_name,
            } => {
                let _ = evt_tx.send(PcEvent::ConnectStarted {
                    tag,
                    address: format!("{host}:{port}"),
                });
                match runtime.block_on(establish(
                    &host,
                    port,
                    fingerprint,
                    token,
                    pair_code,
                    &client_name,
                )) {
                    Ok((new_session, info)) => {
                        session = Some(new_session);
                        let _ = evt_tx.send(PcEvent::Connected {
                            tag,
                            fingerprint: info.fingerprint,
                            token: info.token,
                            server: info.server,
                            scopes: info.scopes,
                            settings_rev: info.settings_rev,
                        });
                    }
                    Err(error) => {
                        let _ = evt_tx.send(PcEvent::Failed {
                            method: "connect".to_string(),
                            error,
                        });
                    }
                }
            }
            PcCommand::Disconnect => {
                session = None;
                let _ = evt_tx.send(PcEvent::Disconnected {
                    reason: "Disconnected".to_string(),
                });
            }
            PcCommand::Cancel => {
                session = None;
                let _ = evt_tx.send(PcEvent::Disconnected {
                    reason: "Cancelled".to_string(),
                });
            }
            PcCommand::Request { method, params } => {
                let method_label = method.clone();
                match session.as_mut() {
                    Some(current) => match runtime.block_on(current.request(&method, &params)) {
                        Ok(result) => {
                            let _ = evt_tx.send(PcEvent::Response { method, result });
                        }
                        Err(error) => {
                            let fatal = error.is_fatal();
                            let _ = evt_tx.send(PcEvent::Failed {
                                method: method_label,
                                error: error.clone(),
                            });
                            if fatal {
                                session = None;
                                let _ = evt_tx.send(PcEvent::Disconnected {
                                    reason: error.message,
                                });
                            }
                        }
                    },
                    None => {
                        let _ = evt_tx.send(PcEvent::Failed {
                            method: method_label,
                            error: PcError::new("not_connected", "Connect to the PC first."),
                        });
                    }
                }
            }
        }
        ctx.request_repaint();
    }
}
