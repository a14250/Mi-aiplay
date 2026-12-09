//! 极简日志：内存环形 + 文件。文件落在 `%APPDATA%\AirPlay\airplay.log`，方便用户回传定位问题。

use std::collections::VecDeque;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

pub type LogRing = Arc<Mutex<VecDeque<String>>>;

static RING: OnceLock<LogRing> = OnceLock::new();
static FILE: OnceLock<Mutex<std::fs::File>> = OnceLock::new();

pub fn ring() -> LogRing {
    RING.get_or_init(|| Arc::new(Mutex::new(VecDeque::with_capacity(400))))
        .clone()
}

pub fn log_path() -> PathBuf {
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("AirPlay").join("airplay.log")
}

pub fn init_file() {
    let p = log_path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = FILE.set(Mutex::new(f));
    }
}

/// 写一条日志：进内存环 + 进文件 + 进控制台（有 console 时）。
pub fn push(level: &str, msg: impl AsRef<str>) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let stamp = fmt_hms(now);
    let line = format!("[{stamp}] {level} {msg}", msg = msg.as_ref());
    if let Ok(mut r) = ring().lock() {
        if r.len() >= 400 {
            r.pop_front();
        }
        r.push_back(line.clone());
    }
    if let Some(f) = FILE.get() {
        if let Ok(mut f) = f.lock() {
            let _ = writeln!(f, "{line}");
        }
    }
}

fn fmt_hms(secs: u64) -> String {
    let s = secs % 86_400;
    format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

macro_rules! logi {
    ($($t:tt)*) => { $crate::logs::push("INFO ", format!($($t)*)) };
}
macro_rules! logw {
    ($($t:tt)*) => { $crate::logs::push("WARN ", format!($($t)*)) };
}
macro_rules! loge {
    ($($t:tt)*) => { $crate::logs::push("ERROR", format!($($t)*)) };
}

pub(crate) use {loge, logi, logw};