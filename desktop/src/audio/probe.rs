//! 麦克风声学延迟探针：把当前正在投送的播放声（参考）与麦克风拾到的声音做 FFT 互相关，
//! 定位相关峰得到音箱端到端声延迟，回写为本机闭环对齐目标。
//!
//! # 口径（诊断用，非协议 RTT）
//! - 互相关峰偏移 = 播出时刻 → 麦克风采到 的声延迟，含编码 / 网络 / 音箱解码 / 声传播 / 麦克风采集缓冲。
//! - 麦克风采集缓冲（声卡环缓）会让读数偏高约一个采集缓冲；环境噪声会拉低相关峰置信度。
//! - 本机监听开着时，本机扬声器串音会产生近峰；这里取合理延迟窗内的主峰。
//!
//! Copyright (c) 2026 a14250。本文件为 cozyting Fork 新增模块，
//! 基于 JasirVoriya/cozyting (AGPL-3.0-only)，以 AGPL-3.0-only 授权。

use super::SAMPLE_RATE;
use crate::logs::{logi, logw};
use rustfft::num_complex::Complex32;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
#[cfg(windows)]
use windows::Win32::Media::Audio::{
    eCapture, eConsole, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
};
#[cfg(windows)]
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};

/// 对齐窗口长度（毫秒）：参考与麦克风都从测量触发点起攒这段等长样本，基准对齐。
const WINDOW_MS: usize = 300;
/// 合理延迟上限（毫秒），超出视为无效峰。
const MAX_LAG_MS: u32 = 1000;
/// 相关峰归一化置信度阈值，低于则标“不可靠”。
const MIN_CONF: f32 = 0.15;
/// 等待两路攒够窗口的超时。
const WAIT_TIMEOUT: Duration = Duration::from_millis(1500);

const WINDOW_FRAMES: usize = SAMPLE_RATE as usize * WINDOW_MS / 1000;
const REF_KEEP_FRAMES: usize = SAMPLE_RATE as usize; // 参考环保留约 1s
const MIC_KEEP_FRAMES: usize = SAMPLE_RATE as usize * 3 / 2; // 麦克风环保留约 1.5s

/// 被测路径：本机扬声器（PC 出声）或音箱（远端出声）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProbeSide {
    Local,
    Speaker,
}

pub struct ProbeShared {
    /// 播出侧参考样本（单声道 f32 @48k），采集线程持续喂入。
    ref_ring: Mutex<VecDeque<f32>>,
    /// 麦克风拾音样本（单声道 f32 @48k）。
    mic_ring: Mutex<VecDeque<f32>>,
    /// 对齐窗口内已攒的参考 / 麦克风帧数。
    ref_count: AtomicU64,
    mic_count: AtomicU64,
    measuring: AtomicBool,
    /// 本机扬声器实测端到端延迟 ms；-1 = 尚未测得。
    local_ms: AtomicI64,
    /// 音箱实测端到端延迟 ms；-1 = 尚未测得。
    speaker_ms: AtomicI64,
    /// 两路各自状态：未测 / 测量中 / 已测 / 不可靠。
    local_state: Mutex<String>,
    speaker_state: Mutex<String>,
    /// 音箱实测回写的闭环目标 ms；0 = 尚未测得。
    pub target_ms: AtomicI64,
}

impl Default for ProbeShared {
    fn default() -> Self {
        Self::new()
    }
}

impl ProbeShared {
    pub fn new() -> Self {
        Self {
            ref_ring: Mutex::new(VecDeque::with_capacity(REF_KEEP_FRAMES)),
            mic_ring: Mutex::new(VecDeque::with_capacity(MIC_KEEP_FRAMES)),
            ref_count: AtomicU64::new(0),
            mic_count: AtomicU64::new(0),
            measuring: AtomicBool::new(false),
            local_ms: AtomicI64::new(-1),
            speaker_ms: AtomicI64::new(-1),
            local_state: Mutex::new("未测".into()),
            speaker_state: Mutex::new("未测".into()),
            target_ms: AtomicI64::new(0),
        }
    }

    /// 采集线程喂入一段当前播放声（交错 i16 立体声），转单声道 f32 入参考环。
    pub fn push_ref_i16(&self, samples: &[i16]) {
        let mut ring = match self.ref_ring.lock() {
            Ok(r) => r,
            Err(_) => return,
        };
        let mut n = 0usize;
        for pair in samples.chunks_exact(2) {
            let mono = (pair[0] as f32 + pair[1] as f32) / (2.0 * 32768.0);
            ring.push_back(mono);
            n += 1;
        }
        while ring.len() > REF_KEEP_FRAMES {
            ring.pop_front();
        }
        self.ref_count.fetch_add(n as u64, Ordering::Relaxed);
    }

    /// 清空对齐窗口（参考 / 麦克风环与计数归零），随后两路从同一起点重新攒样本。
    fn reset_window(&self) {
        if let Ok(mut r) = self.ref_ring.lock() {
            r.clear();
        }
        if let Ok(mut m) = self.mic_ring.lock() {
            m.clear();
        }
        self.ref_count.store(0, Ordering::Relaxed);
        self.mic_count.store(0, Ordering::Relaxed);
    }

    /// 等待两路都攒够一个对齐窗口；超时返回 false。
    fn wait_window(&self) -> bool {
        let t0 = Instant::now();
        while t0.elapsed() < WAIT_TIMEOUT {
            let r = self.ref_count.load(Ordering::Relaxed);
            let m = self.mic_count.load(Ordering::Relaxed);
            if r >= WINDOW_FRAMES as u64 && m >= WINDOW_FRAMES as u64 {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    /// 取两路最近等长窗口（都从对齐起点起，基准一致）。
    fn snapshot(&self) -> (Vec<f32>, Vec<f32>) {
        let take = WINDOW_FRAMES;
        let ref_v: Vec<f32> = self
            .ref_ring
            .lock()
            .map(|r| r.iter().copied().collect::<Vec<f32>>().into_iter().rev().take(take).collect::<Vec<f32>>().into_iter().rev().collect())
            .unwrap_or_default();
        let mic_v: Vec<f32> = self
            .mic_ring
            .lock()
            .map(|r| r.iter().copied().collect::<Vec<f32>>().into_iter().rev().take(take).collect::<Vec<f32>>().into_iter().rev().collect())
            .unwrap_or_default();
        (ref_v, mic_v)
    }

    /// 手动触发一次测量：对齐窗口攒够后互相关求主峰，写入对应路径的实测值。
    /// 仅音箱路径的实测回写为本机闭环对齐目标（让本机拖到音箱同一时刻再播）。
    pub fn measure(self: &Arc<Self>, side: ProbeSide) {
        if self.measuring.swap(true, Ordering::SeqCst) {
            return; // 上一次还在测
        }
        {
            let slot = match side {
                ProbeSide::Local => &self.local_state,
                ProbeSide::Speaker => &self.speaker_state,
            };
            if let Ok(mut s) = slot.lock() {
                *s = "测量中".into();
            }
        }
        self.reset_window();
        let ready = self.wait_window();
        let (reference, mic) = self.snapshot();

        let result = if ready {
            correlate(&reference, &mic)
        } else {
            None
        };
        match result {
            Some((lag, conf)) if conf >= MIN_CONF => {
                let ms = (lag as u64 * 1000 / SAMPLE_RATE as u64) as i64;
                match side {
                    ProbeSide::Local => {
                        self.local_ms.store(ms, Ordering::SeqCst);
                        if let Ok(mut s) = self.local_state.lock() {
                            *s = "已测".into();
                        }
                    }
                    ProbeSide::Speaker => {
                        self.speaker_ms.store(ms, Ordering::SeqCst);
                        self.target_ms.store(ms, Ordering::SeqCst);
                        if let Ok(mut s) = self.speaker_state.lock() {
                            *s = "已测".into();
                        }
                    }
                }
                logi!("麦克风实测[{:?}] {ms}ms（置信度 {conf:.2}）", side);
            }
            Some((_, conf)) => {
                self.mark_unreliable(side);
                logw!("相关峰置信度低（{conf:.2}），延迟测量不可靠");
            }
            None => {
                self.mark_unreliable(side);
                logw!("对齐窗口超时或互相关无有效峰，延迟测量不可靠");
            }
        }
        self.measuring.store(false, Ordering::SeqCst);
    }

    fn mark_unreliable(&self, side: ProbeSide) {
        match side {
            ProbeSide::Local => {
                self.local_ms.store(-1, Ordering::SeqCst);
                if let Ok(mut s) = self.local_state.lock() {
                    *s = "不可靠".into();
                }
            }
            ProbeSide::Speaker => {
                self.speaker_ms.store(-1, Ordering::SeqCst);
                if let Ok(mut s) = self.speaker_state.lock() {
                    *s = "不可靠".into();
                }
            }
        }
    }

    pub fn local_ms(&self) -> i64 {
        self.local_ms.load(Ordering::SeqCst)
    }

    pub fn speaker_ms(&self) -> i64 {
        self.speaker_ms.load(Ordering::SeqCst)
    }

    pub fn local_state(&self) -> String {
        self.local_state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn speaker_state(&self) -> String {
        self.speaker_state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn target_ms(&self) -> i64 {
        self.target_ms.load(Ordering::SeqCst)
    }
}

/// FFT 互相关：返回麦克风相对参考的滞后帧偏移与归一化置信度。
fn correlate(reference: &[f32], mic: &[f32]) -> Option<(u32, f32)> {
    if reference.len() < SAMPLE_RATE as usize / 10 || mic.len() < SAMPLE_RATE as usize / 10 {
        return None;
    }
    let need = reference.len() + mic.len() - 1;
    let mut n = 1usize;
    while n < need {
        n <<= 1;
    }

    let mut planner = rustfft::FftPlanner::<f32>::new();
    let fwd = planner.plan_fft_forward(n);
    let inv = planner.plan_fft_inverse(n);

    let mut r = vec![Complex32::ZERO; n];
    let mut m = vec![Complex32::ZERO; n];
    for (i, &v) in reference.iter().enumerate() {
        r[i] = Complex32::new(v, 0.0);
    }
    for (i, &v) in mic.iter().enumerate() {
        m[i] = Complex32::new(v, 0.0);
    }
    fwd.process(&mut r);
    fwd.process(&mut m);
    for i in 0..n {
        r[i] = r[i] * m[i].conj();
    }
    inv.process(&mut r);

    let max_lag = (MAX_LAG_MS as usize * SAMPLE_RATE as usize / 1000).min(n - 1);
    let mut best = 0usize;
    let mut bestv = f32::MIN;
    for k in 0..=max_lag {
        let v = r[k].re.abs();
        if v > bestv {
            bestv = v;
            best = k;
        }
    }

    let ref_energy: f32 = reference.iter().map(|x| x * x).sum::<f32>().sqrt();
    let mic_energy: f32 = mic.iter().map(|x| x * x).sum::<f32>().sqrt();
    let conf = bestv / (ref_energy * mic_energy + 1e-6);
    if best == 0 || conf < MIN_CONF {
        return Some((best as u32, conf));
    }
    Some((best as u32, conf))
}

/// 麦克风采集线程：打开默认录音设备，拾音转单声道 f32 @48k 入麦克风环。
#[cfg(windows)]
pub fn run_mic(shared: Arc<ProbeShared>, stop: Arc<std::sync::atomic::AtomicBool>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumerator: IMMDeviceEnumerator = match CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) {
            Ok(e) => e,
            Err(e) => {
                logw!("麦克风枚举失败：{e}");
                return;
            }
        };
        let device = match enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) {
            Ok(d) => d,
            Err(e) => {
                logw!("默认录音设备不可用：{e}");
                return;
            }
        };
        let client: IAudioClient = match device.Activate(CLSCTX_ALL, None) {
            Ok(c) => c,
            Err(e) => {
                logw!("麦克风 Activate 失败：{e}");
                return;
            }
        };
        let fmt_ptr = match client.GetMixFormat() {
            Ok(f) => f,
            Err(e) => {
                logw!("麦克风 GetMixFormat 失败：{e}");
                return;
            }
        };
        if fmt_ptr.is_null() {
            logw!("麦克风 GetMixFormat 返回空");
            return;
        }
        let fmt = *fmt_ptr;
        let in_rate = fmt.nSamplesPerSec;
        let in_ch = fmt.nChannels;
        let bits = fmt.wBitsPerSample;

        if let Err(e) = client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            0,
            4_000_000,
            0,
            fmt_ptr,
            None,
        ) {
            logw!("麦克风 Initialize 失败：{e}");
            return;
        }
        let capture: IAudioCaptureClient = match client.GetService() {
            Ok(c) => c,
            Err(e) => {
                logw!("麦克风 GetService 失败：{e}");
                return;
            }
        };
        if let Err(e) = client.Start() {
            logw!("麦克风 Start 失败：{e}");
            return;
        }
        logi!("麦克风采集就绪：{in_rate}Hz {in_ch}ch {bits}bit");

        while !stop.load(std::sync::atomic::Ordering::Relaxed) {
            let packet = match capture.GetNextPacketSize() {
                Ok(n) => n,
                Err(_) => break,
            };
            if packet == 0 {
                std::thread::sleep(Duration::from_millis(4));
                continue;
            }
            let mut data: *mut u8 = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut flags = 0u32;
            if capture
                .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                .is_err()
            {
                break;
            }
            let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
            if !silent && !data.is_null() && frames > 0 {
                let n = frames as usize;
                // 先取出交错单声道 f32 序列（按位深归一化）。
                let mono: Vec<f32> = match bits {
                    32 => {
                        let src = std::slice::from_raw_parts(data as *const f32, n * in_ch as usize);
                        src.chunks_exact(in_ch as usize)
                            .map(|f| {
                                if in_ch >= 2 {
                                    (f[0] + f[1]) * 0.5
                                } else {
                                    f[0]
                                }
                            })
                            .collect()
                    }
                    16 => {
                        let src = std::slice::from_raw_parts(data as *const i16, n * in_ch as usize);
                        src.chunks_exact(in_ch as usize)
                            .map(|f| {
                                let l = f[0] as f32 / 32768.0;
                                let r = if in_ch >= 2 { f[1] as f32 / 32768.0 } else { l };
                                (l + r) * 0.5
                            })
                            .collect()
                    }
                    other => {
                        logw!("麦克风不支持 {other}bit 格式，该帧忽略");
                        Vec::new()
                    }
                };
                // 线性重采样到 48k 并写入麦克风环（无状态，每帧按位置插值）。
                if let Ok(mut ring) = shared.mic_ring.lock() {
                    let out_len = (mono.len() as f64 * SAMPLE_RATE as f64 / in_rate as f64)
                        .ceil() as usize;
                    let ratio = in_rate as f64 / SAMPLE_RATE as f64;
                    for out_i in 0..out_len {
                        let src_pos = out_i as f64 * ratio;
                        let a = src_pos.floor() as usize;
                        let b = (a + 1).min(mono.len().saturating_sub(1));
                        let t = (src_pos - a as f64) as f32;
                        ring.push_back(mono[a] + (mono[b] - mono[a]) * t);
                    }
                    while ring.len() > MIC_KEEP_FRAMES {
                        ring.pop_front();
                    }
                    shared.mic_count.fetch_add(out_len as u64, Ordering::Relaxed);
                }
            }
            let _ = capture.ReleaseBuffer(frames);
        }
        let _ = client.Stop();
    }
}
