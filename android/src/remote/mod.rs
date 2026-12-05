//! Phone-side remote control server ("Mobile Connection").
//!
//! The PC connects over TLS, pairs with a six-digit code and then speaks the
//! length-prefixed JSON protocol in [`protocol`]. All state changes go through
//! `crate::service`, so the phone UI and the PC see exactly the same worker.
//!
//! The listener runs in its own thread with a small tokio runtime because the
//! eframe main loop must never block on network I/O. `apply_settings` is called
//! from the settings save path and is safe to call from the server thread: it
//! only flips atomics and signals a broadcast channel.

pub mod protocol;

mod schema;
mod server;
mod state;
mod tls;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use supbooster_core::data::AppSettings;

pub use state::RemoteStatus;

static SETTINGS_REV: AtomicU64 = AtomicU64::new(1);
static MANAGER: AtomicBool = AtomicBool::new(false);

/// Monotonic revision incremented on every settings write (phone UI or PC).
pub fn settings_rev() -> u64 {
    SETTINGS_REV.load(Ordering::SeqCst)
}

pub fn bump_settings_rev() -> u64 {
    SETTINGS_REV.fetch_add(1, Ordering::SeqCst) + 1
}

/// Starts, stops or re-binds the listener to match the saved settings.
/// Never blocks and never joins the manager thread.
pub fn apply_settings(settings: &AppSettings) {
    let port = if settings.remote_port == 0 {
        8765
    } else {
        settings.remote_port
    };
    let changed = state::configure(settings.remote_enabled, port);
    if settings.remote_enabled && !MANAGER.swap(true, Ordering::SeqCst) {
        spawn_manager();
    }
    if changed {
        state::notify_generation();
    }
}

/// Called when the worker stops. Leaves the manager thread parked.
pub fn stop() {
    if state::is_enabled() {
        state::configure(false, state::port());
        state::notify_generation();
    }
}

pub fn status() -> RemoteStatus {
    state::status()
}

pub fn rotate_pair_code() -> String {
    state::rotate_pair_code()
}

pub fn revoke_device(id: &str) {
    state::remove_device(id);
}

pub fn set_device_trusted(id: &str, trusted: bool) {
    state::set_trusted(id, trusted);
}

fn spawn_manager() {
    let spawned = std::thread::Builder::new()
        .name("supboost-remote".to_string())
        .spawn(|| {
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    MANAGER.store(false, Ordering::SeqCst);
                    state::set_error(Some(format!("remote runtime: {error}")));
                    return;
                }
            };

            runtime.block_on(async move {
                let (tx, _) = tokio::sync::broadcast::channel(16);
                state::set_shutdown_tx(tx.clone());
                loop {
                    if !state::is_enabled() {
                        tokio::time::sleep(Duration::from_millis(300)).await;
                        continue;
                    }
                    let identity = match tls::load_or_create() {
                        Ok(identity) => identity,
                        Err(error) => {
                            state::set_error(Some(error));
                            tokio::time::sleep(Duration::from_secs(2)).await;
                            continue;
                        }
                    };
                    state::set_fingerprint(identity.fingerprint.clone());
                    let acceptor = tokio_rustls::TlsAcceptor::from(identity.config);
                    server::run(state::port(), acceptor, identity.fingerprint, tx.clone()).await;
                    state::set_running(false);
                    tokio::time::sleep(Duration::from_millis(150)).await;
                }
            });
        });

    if let Err(error) = spawned {
        MANAGER.store(false, Ordering::SeqCst);
        state::set_error(Some(format!("remote thread: {error}")));
    }
}
