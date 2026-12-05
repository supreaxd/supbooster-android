//! Phone -> PC remote control client.
//!
//! This is the mirror of the desktop's `src/remote.rs`: the phone connects to
//! the PC's TLS server, pairs with a six-digit code and then speaks the same
//! length-prefixed JSON protocol. The connection runs on a dedicated thread so
//! the eframe UI never blocks on network I/O.

mod client;
mod tls;

pub use tls::normalize_fingerprint;

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use supbooster_core::{crypto, paths};

pub const PROTO_VERSION: u64 = 1;
pub const DEFAULT_PORT: u16 = 8765;

// ─────────────────────────────────────────────────────────────────────────────
// Errors
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct PcError {
    pub code: String,
    pub message: String,
}

impl PcError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn is(&self, code: &str) -> bool {
        self.code == code
    }

    fn is_fatal(&self) -> bool {
        matches!(
            self.code.as_str(),
            "io" | "tls" | "fingerprint" | "timeout" | "closed" | "auth" | "pairing_required"
        )
    }
}

impl std::fmt::Display for PcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Persistence
// ─────────────────────────────────────────────────────────────────────────────

/// A paired PC. `token` is held in memory in plaintext and encrypted on disk.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PcServer {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub fingerprint: String,
    pub token: String,
    #[serde(default)]
    pub last_seen: Option<String>,
    #[serde(default)]
    pub auto_connect: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ServerFile {
    #[serde(default)]
    servers: Vec<PcServer>,
}

fn config_dir() -> PathBuf {
    let dir = paths::ensure_config_dir().join("remote_client");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn servers_path() -> PathBuf {
    config_dir().join("pc_servers.json")
}

pub fn load_servers() -> Vec<PcServer> {
    let Ok(text) = std::fs::read_to_string(servers_path()) else {
        return Vec::new();
    };
    let Ok(mut file) = serde_json::from_str::<ServerFile>(&text) else {
        return Vec::new();
    };
    for server in &mut file.servers {
        server.token = crypto::decrypt_string(&server.token);
    }
    file.servers
}

pub fn save_servers(servers: &[PcServer]) -> Result<(), String> {
    let file = ServerFile {
        servers: servers
            .iter()
            .cloned()
            .map(|mut server| {
                server.token = crypto::encrypt_string(&server.token);
                server
            })
            .collect(),
    };
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    std::fs::write(servers_path(), text).map_err(|e| e.to_string())
}

pub fn now_label() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0_u8; bytes];
    if getrandom::getrandom(&mut buffer).is_err() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or(1);
        for (index, slot) in buffer.iter_mut().enumerate() {
            *slot = ((nanos >> ((index % 16) * 8)) & 0xff) as u8;
        }
    }
    hex::encode(buffer)
}

static PHONE_ID: OnceLock<String> = OnceLock::new();

/// Stable per-phone id sent in `hello`; the PC scopes tokens to it.
pub fn phone_device_id() -> String {
    PHONE_ID
        .get_or_init(|| {
            let path = config_dir().join("phone_id.txt");
            if let Ok(id) = std::fs::read_to_string(&path) {
                let id = id.trim().to_string();
                if !id.is_empty() {
                    return id;
                }
            }
            let id = format!("phone-{}", random_hex(8));
            let _ = std::fs::write(&path, &id);
            id
        })
        .clone()
}

pub fn default_client_name() -> String {
    std::env::var("MODEL")
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "SupBoost Phone".to_string())
}

// ─────────────────────────────────────────────────────────────────────────────
// Wire types
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default)]
pub struct ServerInfo {
    pub name: String,
    pub version: String,
    pub platform: String,
    pub device_id: String,
}

#[derive(Debug)]
pub enum PcCommand {
    Probe {
        host: String,
        port: u16,
    },
    Connect {
        tag: u64,
        host: String,
        port: u16,
        fingerprint: Option<String>,
        token: Option<String>,
        pair_code: Option<String>,
        client_name: String,
    },
    Disconnect,
    Cancel,
    Request {
        method: String,
        params: Value,
    },
}

#[derive(Debug, Clone)]
pub enum PcEvent {
    ProbeOk {
        fingerprint: String,
    },
    ConnectStarted {
        tag: u64,
        address: String,
    },
    Connected {
        tag: u64,
        fingerprint: String,
        token: Option<String>,
        server: ServerInfo,
        scopes: Vec<String>,
        settings_rev: Option<u64>,
    },
    Disconnected {
        reason: String,
    },
    Response {
        method: String,
        result: Value,
    },
    Failed {
        method: String,
        error: PcError,
    },
    Info(String),
}

// ─────────────────────────────────────────────────────────────────────────────
// Handle used by the UI
// ─────────────────────────────────────────────────────────────────────────────

pub struct PcClient {
    cmd_tx: Sender<PcCommand>,
    evt_rx: Receiver<PcEvent>,
}

impl PcClient {
    pub fn spawn(ctx: egui::Context) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("supboost-remote-client".to_string())
            .spawn(move || client::worker(cmd_rx, evt_tx, ctx))
            .ok();
        Self { cmd_tx, evt_rx }
    }

    pub fn send(&self, command: PcCommand) {
        let _ = self.cmd_tx.send(command);
    }

    pub fn poll(&self) -> Vec<PcEvent> {
        self.evt_rx.try_iter().collect()
    }
}
