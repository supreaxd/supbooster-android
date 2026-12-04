//! Process priority helpers for Android.
//!
//! Android has no `powerprofilesctl`/`systemd-inhibit`; the foreground service
//! owns the wake lock instead. Only the portable nice-level part is kept.

use std::sync::atomic::{AtomicU32, Ordering};

static ACTIVE_BOOST_COUNT: AtomicU32 = AtomicU32::new(0);

#[cfg(unix)]
fn set_nice(nice: i32) -> bool {
    let mut all_ok = unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, nice) == 0 };

    if let Ok(tasks) = std::fs::read_dir("/proc/self/task") {
        for task in tasks.flatten() {
            let Some(tid) = task
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<libc::id_t>().ok())
            else {
                continue;
            };
            if unsafe { libc::setpriority(libc::PRIO_PROCESS, tid, nice) } != 0
                && std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
            {
                all_ok = false;
            }
        }
    }

    all_ok
}

#[cfg(not(unix))]
fn set_nice(_nice: i32) -> bool {
    true
}

pub fn set_process_priority(priority: &str) {
    let nice = match priority {
        "BelowNormal" => 10,
        "Idle" => 19,
        _ => 0,
    };
    if !set_nice(nice) {
        crate::logger::log_warn(&format!(
            "Could not set process priority to nice {nice}; Android may restrict lowering it."
        ));
    }
}

pub fn boost_started() {
    ACTIVE_BOOST_COUNT.fetch_add(1, Ordering::Relaxed);
}

pub fn boost_stopped() {
    ACTIVE_BOOST_COUNT.fetch_sub(1, Ordering::Relaxed);
}

pub fn active_boost_count() -> u32 {
    ACTIVE_BOOST_COUNT.load(Ordering::Relaxed)
}

pub fn is_low_performance_active() -> bool {
    false
}

/// Checks whether `now_min` is inside `[start_min, end_min)`, wrapping midnight.
pub fn is_within_time_window(start_min: u32, end_min: u32, now_min: u32) -> bool {
    let start = start_min % 1440;
    let end = end_min % 1440;
    let now = now_min % 1440;
    if start == end {
        true
    } else if start < end {
        now >= start && now < end
    } else {
        now >= start || now < end
    }
}
