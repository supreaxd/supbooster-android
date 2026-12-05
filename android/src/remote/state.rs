//! Runtime state for the remote server: pairing, paired devices and the
//! connection manager flags. Everything that must survive a restart (device
//! tokens, the phone's stable id) lives in the app private config directory.

use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use supbooster_core::{crypto, paths};
use tokio::sync::broadcast;

pub static ENABLED: AtomicBool = AtomicBool::new(false);
pub static RUNNING: AtomicBool = AtomicBool::new(false);
pub static PORT: AtomicU16 = AtomicU16::new(8765);
pub static GENERATION: AtomicU64 = AtomicU64::new(0);

const PAIR_TTL: Duration = Duration::from_secs(600);
const PAIR_LOCK: Duration = Duration::from_secs(300);
const MAX_ATTEMPTS: u32 = 5;

#[derive(Clone, Debug)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub scopes: Vec<String>,
    pub trusted: bool,
    pub created_at: String,
    pub last_seen: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct RemoteStatus {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    pub pair_code: Option<String>,
    pub pair_seconds_left: u64,
    pub devices: Vec<DeviceInfo>,
    pub lan_addrs: Vec<String>,
    pub last_error: Option<String>,
    pub fingerprint: Option<String>,
    pub server_id: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct StoredDevice {
    id: String,
    #[serde(default)]
    name: String,
    token: String,
    #[serde(default)]
    scopes: Vec<String>,
    #[serde(default)]
    trusted: bool,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    last_seen: Option<String>,
}

impl StoredDevice {
    fn public(&self) -> DeviceInfo {
        DeviceInfo {
            id: self.id.clone(),
            name: self.name.clone(),
            scopes: self.scopes.clone(),
            trusted: self.trusted,
            created_at: self.created_at.clone(),
            last_seen: self.last_seen.clone(),
        }
    }
}

#[derive(Default)]
struct PairState {
    code: Option<String>,
    created_at: Option<Instant>,
    attempts: u32,
    locked_until: Option<Instant>,
}

fn config_dir() -> std::path::PathBuf {
    let dir = paths::ensure_config_dir().join("remote");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn devices_path() -> std::path::PathBuf {
    config_dir().join("devices.json")
}

fn state_path() -> std::path::PathBuf {
    config_dir().join("state.json")
}

fn devices_cell() -> &'static Mutex<Vec<StoredDevice>> {
    static CELL: OnceLock<Mutex<Vec<StoredDevice>>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(load_devices()))
}

fn pair_cell() -> &'static Mutex<PairState> {
    static CELL: OnceLock<Mutex<PairState>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(PairState::default()))
}

static SERVER_ID: OnceLock<String> = OnceLock::new();
static FINGERPRINT: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static LAST_ERROR: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static LAN_ADDRS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
static STARTED_AT: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
static SHUTDOWN_TX: OnceLock<Mutex<Option<broadcast::Sender<u64>>>> = OnceLock::new();

fn fingerprint_cell() -> &'static Mutex<Option<String>> {
    FINGERPRINT.get_or_init(|| Mutex::new(None))
}

fn error_cell() -> &'static Mutex<Option<String>> {
    LAST_ERROR.get_or_init(|| Mutex::new(None))
}

fn lan_cell() -> &'static Mutex<Vec<String>> {
    LAN_ADDRS.get_or_init(|| Mutex::new(Vec::new()))
}

fn started_cell() -> &'static Mutex<Option<Instant>> {
    STARTED_AT.get_or_init(|| Mutex::new(None))
}

fn shutdown_cell() -> &'static Mutex<Option<broadcast::Sender<u64>>> {
    SHUTDOWN_TX.get_or_init(|| Mutex::new(None))
}

#[derive(Serialize, Deserialize, Default)]
struct StateFile {
    #[serde(default)]
    server_id: String,
}

fn load_devices() -> Vec<StoredDevice> {
    let raw = match std::fs::read_to_string(devices_path()) {
        Ok(raw) => raw,
        Err(_) => return Vec::new(),
    };
    let mut devices: Vec<StoredDevice> = serde_json::from_str(&raw).unwrap_or_default();
    for device in &mut devices {
        device.token = crypto::decrypt_string(&device.token);
    }
    devices
}

fn persist_devices(devices: &[StoredDevice]) {
    let mut stored = devices.to_vec();
    for device in &mut stored {
        device.token = crypto::encrypt_string(&device.token);
    }
    let encoded = match serde_json::to_string_pretty(&stored) {
        Ok(encoded) => encoded,
        Err(_) => return,
    };
    let path = devices_path();
    let _ = std::fs::write(&path, encoded);
    #[cfg(target_os = "android")]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
}

pub fn server_id() -> String {
    SERVER_ID
        .get_or_init(|| {
            if let Ok(raw) = std::fs::read_to_string(state_path()) {
                if let Ok(state) = serde_json::from_str::<StateFile>(&raw) {
                    if !state.server_id.trim().is_empty() {
                        return state.server_id;
                    }
                }
            }
            let id = format!("android-{}", random_hex(6));
            let state = StateFile {
                server_id: id.clone(),
            };
            if let Ok(encoded) = serde_json::to_string_pretty(&state) {
                let _ = std::fs::write(state_path(), encoded);
            }
            id
        })
        .clone()
}

pub fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0_u8; bytes];
    if getrandom::getrandom(&mut buffer).is_err() {
        // Extremely unlikely; fall back to the clock so we never emit zeros.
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

pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

pub fn port() -> u16 {
    PORT.load(Ordering::SeqCst)
}

pub fn generation() -> u64 {
    GENERATION.load(Ordering::SeqCst)
}

/// Applies a new enabled/port configuration. Returns `true` when something
/// changed and the manager must re-bind.
pub fn configure(enabled: bool, port: u16) -> bool {
    let old_enabled = ENABLED.swap(enabled, Ordering::SeqCst);
    let old_port = PORT.swap(port, Ordering::SeqCst);
    if old_enabled != enabled || old_port != port {
        GENERATION.fetch_add(1, Ordering::SeqCst);
        true
    } else {
        false
    }
}

pub fn set_shutdown_tx(tx: broadcast::Sender<u64>) {
    if let Ok(mut cell) = shutdown_cell().lock() {
        *cell = Some(tx);
    }
}

pub fn notify_generation() {
    let generation = generation();
    if let Ok(cell) = shutdown_cell().lock() {
        if let Some(tx) = cell.as_ref() {
            let _ = tx.send(generation);
        }
    }
}

pub fn set_running(running: bool) {
    RUNNING.store(running, Ordering::SeqCst);
    if let Ok(mut cell) = started_cell().lock() {
        if running {
            if cell.is_none() {
                *cell = Some(Instant::now());
            }
        } else {
            *cell = None;
        }
    }
}

pub fn uptime_secs() -> u64 {
    started_cell()
        .lock()
        .ok()
        .and_then(|cell| cell.map(|started| started.elapsed().as_secs()))
        .unwrap_or(0)
}

pub fn set_error(error: Option<String>) {
    if let Ok(mut cell) = error_cell().lock() {
        *cell = error;
    }
}

pub fn set_fingerprint(fingerprint: String) {
    if let Ok(mut cell) = fingerprint_cell().lock() {
        *cell = Some(fingerprint);
    }
}

pub fn fingerprint() -> Option<String> {
    fingerprint_cell().lock().ok().and_then(|cell| cell.clone())
}

pub fn set_lan_addrs(addrs: Vec<String>) {
    if let Ok(mut cell) = lan_cell().lock() {
        *cell = addrs;
    }
}

pub fn lan_addrs() -> Vec<String> {
    lan_cell()
        .lock()
        .map(|cell| cell.clone())
        .unwrap_or_default()
}

fn now_label() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn rotate_pair_code() -> String {
    let code = format!("{:06}", random_number() % 1_000_000);
    if let Ok(mut pair) = pair_cell().lock() {
        pair.code = Some(code.clone());
        pair.created_at = Some(Instant::now());
        pair.attempts = 0;
        pair.locked_until = None;
    }
    code
}

fn random_number() -> u32 {
    let mut bytes = [0_u8; 4];
    if getrandom::getrandom(&mut bytes).is_err() {
        return (SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or(1)
            % u32::MAX as u128) as u32;
    }
    u32::from_be_bytes(bytes)
}

pub fn pair_code() -> Option<String> {
    let mut pair = pair_cell().lock().ok()?;
    match (pair.code.clone(), pair.created_at) {
        (Some(code), Some(created)) if created.elapsed() < PAIR_TTL => Some(code),
        _ => {
            pair.code = None;
            None
        }
    }
}

pub fn pair_seconds_left() -> u64 {
    let pair = match pair_cell().lock() {
        Ok(pair) => pair,
        Err(_) => return 0,
    };
    match (pair.code.as_ref(), pair.created_at) {
        (Some(_), Some(created)) => PAIR_TTL.saturating_sub(created.elapsed()).as_secs(),
        _ => 0,
    }
}

/// Verifies a pairing code. Successful use burns the code; repeated failures
/// lock pairing for five minutes.
pub fn verify_pair_code(input: &str) -> Result<(), (&'static str, &'static str)> {
    let mut pair = pair_cell()
        .lock()
        .map_err(|_| ("internal", "pairing state unavailable"))?;
    if let Some(until) = pair.locked_until {
        if Instant::now() < until {
            return Err((
                "pairing_locked",
                "Too many wrong codes. Try again in a few minutes.",
            ));
        }
        pair.locked_until = None;
    }
    let valid = match (pair.code.as_ref(), pair.created_at) {
        (Some(code), Some(created)) => created.elapsed() < PAIR_TTL && code == input.trim(),
        _ => false,
    };
    if valid {
        pair.code = None;
        pair.attempts = 0;
        return Ok(());
    }
    pair.attempts += 1;
    if pair.attempts >= MAX_ATTEMPTS {
        pair.attempts = 0;
        pair.locked_until = Some(Instant::now() + PAIR_LOCK);
        return Err((
            "pairing_locked",
            "Too many wrong codes. Pairing is locked for five minutes.",
        ));
    }
    Err(("bad_code", "The pairing code is wrong or expired."))
}

pub fn devices() -> Vec<DeviceInfo> {
    devices_cell()
        .lock()
        .map(|devices| devices.iter().map(StoredDevice::public).collect())
        .unwrap_or_default()
}

pub fn find_by_token(token: &str) -> Option<DeviceInfo> {
    if token.is_empty() {
        return None;
    }
    devices_cell()
        .lock()
        .ok()?
        .iter()
        .find(|device| device.token == token)
        .map(StoredDevice::public)
}

pub fn touch_device(id: &str) {
    let mut devices = match devices_cell().lock() {
        Ok(devices) => devices,
        Err(_) => return,
    };
    if let Some(device) = devices.iter_mut().find(|device| device.id == id) {
        device.last_seen = Some(now_label());
        persist_devices(&devices);
    }
}

pub fn upsert_device(id: &str, name: &str, token: &str, scopes: Vec<String>) -> DeviceInfo {
    let mut devices = match devices_cell().lock() {
        Ok(devices) => devices,
        Err(_) => {
            return DeviceInfo {
                id: id.to_string(),
                name: name.to_string(),
                scopes,
                trusted: false,
                created_at: now_label(),
                last_seen: Some(now_label()),
            }
        }
    };
    if let Some(device) = devices.iter_mut().find(|device| device.id == id) {
        device.name = name.to_string();
        device.token = token.to_string();
        device.scopes = scopes;
        device.last_seen = Some(now_label());
        let public = device.public();
        persist_devices(&devices);
        return public;
    }
    let device = StoredDevice {
        id: id.to_string(),
        name: name.to_string(),
        token: token.to_string(),
        scopes,
        trusted: false,
        created_at: now_label(),
        last_seen: Some(now_label()),
    };
    let public = device.public();
    devices.push(device);
    persist_devices(&devices);
    public
}

pub fn set_trusted(id: &str, trusted: bool) {
    if let Ok(mut devices) = devices_cell().lock() {
        if let Some(device) = devices.iter_mut().find(|device| device.id == id) {
            device.trusted = trusted;
            persist_devices(&devices);
        }
    }
}

pub fn remove_device(id: &str) {
    if let Ok(mut devices) = devices_cell().lock() {
        devices.retain(|device| device.id != id);
        persist_devices(&devices);
    }
}

pub fn status() -> RemoteStatus {
    RemoteStatus {
        enabled: is_enabled(),
        running: RUNNING.load(Ordering::SeqCst),
        port: port(),
        pair_code: pair_code(),
        pair_seconds_left: pair_seconds_left(),
        devices: devices(),
        lan_addrs: lan_addrs(),
        last_error: error_cell().lock().ok().and_then(|cell| cell.clone()),
        fingerprint: fingerprint(),
        server_id: server_id(),
    }
}
