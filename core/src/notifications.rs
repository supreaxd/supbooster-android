//! Notification bridge.
//!
//! The Linux build shells out to `notify-send`/`zenity`; Android has no such
//! programs. The worker currently mirrors notifications into the app log, and
//! the foreground-service notification remains the user-visible status. A
//! later milestone can forward these events through JNI to the Java service.

pub fn show_toast(title: &str, message: &str) {
    crate::logger::log_info(&format!("[notification] {title}: {message}"));
}
