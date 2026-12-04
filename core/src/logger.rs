use chrono::Local;
use std::collections::VecDeque;
use std::fs::{remove_file, rename, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum LogLevel {
    Info,
    Success,
    Warn,
    Error,
}

impl LogLevel {
    pub fn badge(self) -> &'static str {
        match self {
            LogLevel::Info => "INFO",
            LogLevel::Success => "SUCCESS",
            LogLevel::Warn => "WARN",
            LogLevel::Error => "ERROR",
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct LogEntry {
    pub timestamp: String,
    pub level: LogLevel,
    pub message: String,
}

static LOG_BUFFER: OnceLock<Mutex<VecDeque<LogEntry>>> = OnceLock::new();
static LOG_FILE: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

fn parse_log_line(line: &str) -> Option<LogEntry> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest1) = trimmed.strip_prefix('[') {
        if let Some((ts, after_ts)) = rest1.split_once(']') {
            let after_ts = after_ts.trim_start();
            if let Some(rest2) = after_ts.strip_prefix('[') {
                if let Some((lvl_s, msg)) = rest2.split_once(']') {
                    let level = match lvl_s.trim().to_ascii_uppercase().as_str() {
                        "SUCC" | "SUCCESS" => LogLevel::Success,
                        "WARN" | "WARNING" => LogLevel::Warn,
                        "ERROR" | "ERR" => LogLevel::Error,
                        _ => LogLevel::Info,
                    };
                    return Some(LogEntry {
                        timestamp: ts.trim().to_string(),
                        level,
                        message: msg.trim_start().to_string(),
                    });
                }
            }
            return Some(LogEntry {
                timestamp: ts.trim().to_string(),
                level: LogLevel::Info,
                message: after_ts.to_string(),
            });
        }
    }
    Some(LogEntry {
        timestamp: Local::now().format("%H:%M:%S").to_string(),
        level: LogLevel::Info,
        message: trimmed.to_string(),
    })
}

fn load_persisted_logs_into(buf: &mut VecDeque<LogEntry>) {
    let path = log_file_path();
    let Ok(content) = std::fs::read_to_string(&path) else {
        return;
    };
    let lines: Vec<&str> = content.lines().collect();
    let start = lines.len().saturating_sub(500);
    for line in &lines[start..] {
        if let Some(entry) = parse_log_line(line) {
            if buf.len() >= 500 {
                buf.pop_front();
            }
            buf.push_back(entry);
        }
    }
}

fn get_buffer() -> &'static Mutex<VecDeque<LogEntry>> {
    LOG_BUFFER.get_or_init(|| {
        let mut buf = VecDeque::with_capacity(600);
        load_persisted_logs_into(&mut buf);
        Mutex::new(buf)
    })
}

fn log_dir() -> PathBuf {
    let dir = crate::paths::ensure_data_dir().join("logs");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn log_file_path() -> PathBuf {
    log_dir().join("steambooster.log")
}

fn get_log_file() -> &'static Mutex<Option<PathBuf>> {
    LOG_FILE.get_or_init(|| Mutex::new(None))
}

fn ensure_log_file_initialized() {
    let mut guard = get_log_file().lock().unwrap();
    if guard.is_none() {
        *guard = Some(log_file_path());
    }
}

fn rotate_log_if_needed(path: &PathBuf) {
    let max_size = 5_000_000u64; // 5 MB
    let max_files = 3u32;

    if let Ok(meta) = std::fs::metadata(path) {
        if meta.len() < max_size {
            return;
        }
    } else {
        return;
    }

    // Rotate: steambooster.log.3 -> delete, .2 -> .3, .1 -> .2, .log -> .1
    for i in (1..max_files).rev() {
        let from = path.with_extension(format!("log.{}", i));
        let to = path.with_extension(format!("log.{}", i + 1));
        if from.exists() {
            if i + 1 == max_files {
                let _ = remove_file(&from);
            } else {
                let _ = rename(&from, &to);
            }
        }
    }
    let _ = rename(path, &path.with_extension("log.1"));
}

fn append_to_file(level: LogLevel, timestamp: &str, message: &str) {
    ensure_log_file_initialized();
    let path = match get_log_file().lock().unwrap().as_ref() {
        Some(p) => p.clone(),
        None => return,
    };

    rotate_log_if_needed(&path);

    let level_str = match level {
        LogLevel::Info => "INFO",
        LogLevel::Success => "SUCC",
        LogLevel::Warn => "WARN",
        LogLevel::Error => "ERROR",
    };

    let line = format!("[{}] [{}] {}\n", timestamp, level_str, message);

    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(line.as_bytes());
    }
}

pub fn log(level: LogLevel, message: &str) {
    let now = Local::now();
    let time_str = now.format("%H:%M:%S").to_string();
    let entry = LogEntry {
        timestamp: time_str.clone(),
        level,
        message: message.to_string(),
    };
    let mut buf = get_buffer().lock().unwrap();
    if buf.len() >= 500 {
        buf.pop_front();
    }
    buf.push_back(entry);

    // Also write to file
    append_to_file(level, &time_str, message);

    // Mirror into the platform logger. On Android this is `android_logger`
    // (visible through logcat); desktop builds without a logger ignore it.
    match level {
        LogLevel::Error => log::error!(target: "supboost", "{message}"),
        LogLevel::Warn => log::warn!(target: "supboost", "{message}"),
        LogLevel::Success => log::info!(target: "supboost", "OK: {message}"),
        LogLevel::Info => log::info!(target: "supboost", "{message}"),
    }
}

pub fn log_info(message: &str) {
    log(LogLevel::Info, message);
}

pub fn log_success(message: &str) {
    log(LogLevel::Success, message);
}

pub fn log_warn(message: &str) {
    log(LogLevel::Warn, message);
}

pub fn log_error(message: &str) {
    log(LogLevel::Error, message);
}

pub fn get_logs() -> Vec<LogEntry> {
    let buf = get_buffer().lock().unwrap();
    buf.iter().cloned().collect()
}

pub fn clear_logs() {
    let mut buf = get_buffer().lock().unwrap();
    buf.clear();
    ensure_log_file_initialized();
    if let Some(ref p) = *get_log_file().lock().unwrap() {
        let _ = std::fs::write(p, "");
    }
}

/// Dışa aktarılan veya yedeklenen log dosyasını (.txt, .log, .csv, .json) içe aktarır ve kalıcı dosyaya ekler.
pub fn import_logs_file(path: &std::path::Path) -> Result<usize, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("Log dosyası okunamadı: {}", e))?;
    let mut imported: Vec<LogEntry> = Vec::new();
    let trimmed = raw.trim();

    if path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("json"))
        .unwrap_or(false)
        || trimmed.starts_with('[')
    {
        if let Ok(entries) = serde_json::from_str::<Vec<LogEntry>>(trimmed) {
            imported = entries;
        }
    }

    if imported.is_empty() {
        for (idx, line) in raw.lines().enumerate() {
            let l = line.trim();
            if l.is_empty() {
                continue;
            }
            if idx == 0 && l.eq_ignore_ascii_case("timestamp,level,message") {
                continue;
            }
            if path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("csv"))
                .unwrap_or(false)
            {
                let mut parts = l.splitn(3, ',');
                if let (Some(ts), Some(lvl), Some(msg)) = (parts.next(), parts.next(), parts.next())
                {
                    let level = match lvl.trim().to_ascii_uppercase().as_str() {
                        "SUCC" | "SUCCESS" => LogLevel::Success,
                        "WARN" | "WARNING" => LogLevel::Warn,
                        "ERROR" | "ERR" => LogLevel::Error,
                        _ => LogLevel::Info,
                    };
                    imported.push(LogEntry {
                        timestamp: ts.trim().to_string(),
                        level,
                        message: msg.trim().replace("\"\"", "\""),
                    });
                    continue;
                }
            }
            if let Some(entry) = parse_log_line(l) {
                imported.push(entry);
            }
        }
    }

    if imported.is_empty() {
        return Err("Dosyada içe aktarılabilir geçerli log satırı bulunamadı.".to_string());
    }

    let count = imported.len();
    let mut buf = get_buffer().lock().unwrap();
    for entry in imported {
        append_to_file(entry.level, &entry.timestamp, &entry.message);
        if buf.len() >= 500 {
            buf.pop_front();
        }
        buf.push_back(entry);
    }
    Ok(count)
}

/// Canlı logları CSV olarak dışa aktarır
pub fn export_logs_csv(path: &std::path::Path) -> Result<(), String> {
    let logs = get_logs();
    if logs.is_empty() {
        return Err("Dışa aktarılacak log kaydı bulunamadı.".to_string());
    }
    let mut csv = String::from("timestamp,level,message\n");
    for entry in &logs {
        csv.push_str(&format!(
            "{},{},{}\n",
            entry.timestamp,
            entry.level.badge(),
            entry.message.replace('"', "\"\"")
        ));
    }
    std::fs::write(path, csv)
        .map(|_| ())
        .map_err(|e| format!("Log CSV dışa aktarma hatası: {}", e))
}

/// Canlı logları metin dosyası olarak dışa aktarır
pub fn export_logs_txt(path: &std::path::Path) -> Result<(), String> {
    let logs = get_logs();
    if logs.is_empty() {
        return Err("Dışa aktarılacak log kaydı bulunamadı.".to_string());
    }
    let mut text = String::new();
    for entry in &logs {
        text.push_str(&format!(
            "[{}] [{}] {}\n",
            entry.timestamp,
            entry.level.badge(),
            entry.message
        ));
    }
    std::fs::write(path, text)
        .map(|_| ())
        .map_err(|e| format!("Log TXT dışa aktarma hatası: {}", e))
}
