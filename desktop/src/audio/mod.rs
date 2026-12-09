//! 采集 → 编码 → 送 AU 的总入口。
//!
//! Windows 下：WASAPI 回环（抓系统正在播的声音）→ 重采样到 48k 立体声 PCM16
//! → Media Foundation AAC-LC 编码 → 每帧一个裸 AU 推给 core。
//! 其它平台：按 21.3ms 节奏推静音帧，仅用于本机逻辑自检。

use cozyting_core::session::CapturedAu;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[cfg(windows)]
mod mf;
#[cfg(windows)]
mod wasapi;

pub const FRAME_SAMPLES: usize = 1024;
pub const SAMPLE_RATE: u32 = 48_000;

#[derive(Default, Clone)]
pub struct AudioStatus {
    pub device: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub bits: u16,
    pub kbps: f32,
    pub frames: u64,
    pub running: bool,
    pub error: String,
}

/// 线性插值重采样到 48k 立体声（Windows 混音器常见 44.1k/48k，两者都覆盖）。
pub struct Resampler {
    in_rate: f64,
    pos: f64,
    prev: [f32; 2],
    primed: bool,
}

impl Resampler {
    pub fn new(in_rate: u32) -> Self {
        Self {
            in_rate: in_rate as f64,
            pos: 0.0,
            prev: [0.0; 2],
            primed: false,
        }
    }

    pub fn step(&self) -> f64 {
        self.in_rate / SAMPLE_RATE as f64
    }

    /// 输入交错的立体声 float 片段，追加到 `out`（交错 s16）。
    pub fn push(&mut self, input: &[[f32; 2]], out: &mut Vec<i16>) {
        if (self.in_rate - SAMPLE_RATE as f64).abs() < 0.5 {
            for s in input {
                out.push(to_i16(s[0]));
                out.push(to_i16(s[1]));
            }
            return;
        }
        let step = self.step();
        for s in input {
            if !self.primed {
                self.prev = *s;
                self.primed = true;
                continue;
            }
            while self.pos <= 1.0 {
                let a = self.prev;
                let b = *s;
                let t = self.pos as f32;
                let l = a[0] + (b[0] - a[0]) * t;
                let r = a[1] + (b[1] - a[1]) * t;
                out.push(to_i16(l));
                out.push(to_i16(r));
                self.pos += step;
            }
            self.pos -= 1.0;
            self.prev = *s;
        }
    }
}

#[inline]
fn to_i16(v: f32) -> i16 {
    let v = v.clamp(-1.0, 1.0);
    (v * 32767.0).round() as i16
}

pub fn spawn(
    tx: SyncSender<CapturedAu>,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<AudioStatus>>,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("airplay-audio".into())
        .spawn(move || {
            #[cfg(windows)]
            {
                if let Err(e) = wasapi::run(tx.clone(), stop.clone(), status.clone()) {
                    if let Ok(mut s) = status.lock() {
                        s.error = e.clone();
                        s.running = false;
                    }
                    crate::logs::loge!("采集线程退出：{e}");
                }
            }
            #[cfg(not(windows))]
            {
                let _ = &status;
                while !stop.load(Ordering::Relaxed) {
                    let au = CapturedAu {
                        capture_us: cozyting_core::clock::now_us(),
                        aac: cozyting_core::session::SILENT_AAC_LC_STEREO.to_vec(),
                    };
                    if tx.send(au).is_err() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(21));
                }
            }
        })
        .expect("spawn audio thread")
}

/// 码率统计：每 500ms 由采集线程喂一次 (累计字节, 时刻)。
pub struct BitrateMeter {
    last_t: Instant,
    last_bytes: u64,
    pub kbps: f32,
}

impl BitrateMeter {
    pub fn new() -> Self {
        Self {
            last_t: Instant::now(),
            last_bytes: 0,
            kbps: 0.0,
        }
    }
    pub fn account(&mut self, total_bytes: u64) {
        let dt = self.last_t.elapsed().as_secs_f32();
        if dt < 0.5 {
            return;
        }
        let db = total_bytes.saturating_sub(self.last_bytes) as f32;
        let inst = db * 8.0 / 1000.0 / dt;
        self.kbps = if self.kbps <= 0.1 {
            inst
        } else {
            self.kbps * 0.6 + inst * 0.4
        };
        self.last_t = Instant::now();
        self.last_bytes = total_bytes;
    }
}