//! 本机同步出声（本地监听）：旁路采集到的 48k / PCM16 / 立体声 PCM，
//! 经 WASAPI 共享模式渲染到默认播放设备。
//!
//! 闭环对齐（对应 Android `LocalMonitorOutput`）：
//! - 内部环形缓冲 + 独立喂送线程，按渲染设备节奏取数；
//! - 每秒统计「已写入轨道未播出的帧 + 环内待播帧」= 本机相对采集时刻的真实延迟；
//! - 与本次投送的目标延迟（音箱侧端到端延迟均值）比较，误差 >25ms 时每轮
//!   补 ≤10ms 静音（本机太早）或丢帧（本机太晚），连续微调避免可听爆点。
//!
//! Copyright (c) 2026 a14250。本文件为 cozyting Fork 新增模块，
//! 基于 JasirVoriya/cozyting (AGPL-3.0-only)，以 AGPL-3.0-only 授权。
//!
//! 响度直接走系统默认端点主音量（接管时记下原值，关闭/停止时还原），不在应用内做增益。

use super::SAMPLE_RATE;
use crate::logs::{loge, logi, logw};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
#[cfg(windows)]
use windows::core::Result;
#[cfg(windows)]
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioClient, IAudioClock, IAudioRenderClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_EXCLUSIVE,
    AUDCLNT_SHAREMODE_SHARED,
};
#[cfg(windows)]
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};

const BYTES_PER_MS: usize = SAMPLE_RATE as usize * 2 /*ch*/ * 2 /*b16*/ / 1000; // 192
const RING_CAP: usize = SAMPLE_RATE as usize * 3 * 4; // 3 秒
const SYNC_TOLERANCE_MS: i64 = 25;
const SYNC_STEP_MS: i64 = 10;
const SYNC_STEP_FINE_MS: i64 = 5; // 接近目标时的细步长，防过冲
const SYNC_STEP_MAX_MS: i64 = 20; // 偏差大时单拍步长上限，避免可听爆点
const SYNC_HIST_LEN: usize = 3; // 实测延迟滑动平均拍数
const CHUNK: usize = 4096;
/// 本机环形缓冲绝对水位上限：超过即强制丢帧排水，杜绝缓冲堆积到近 1s。
const MAX_RING_MS: i64 = 300;

/// COM 接口句柄不是默认 Send；我们在 Mutex 保护下跨线程访问，显式包一层。
#[cfg(windows)]
struct ComSend<T>(T);
#[cfg(windows)]
unsafe impl<T> Send for ComSend<T> {}

struct MixFmt {
    #[cfg(windows)]
    rate: u32,
    #[cfg(windows)]
    ch: u16,
    #[cfg(windows)]
    bits: u16,
}

struct Inner {
    #[cfg(windows)]
    client: Option<ComSend<IAudioClient>>,
    #[cfg(windows)]
    render: Option<ComSend<IAudioRenderClient>>,
    #[cfg(windows)]
    clock: Option<ComSend<IAudioClock>>,
    #[cfg(windows)]
    fmt: MixFmt,
    #[cfg(windows)]
    buffer_frames: u32,
    /// 当前渲染是否走 WASAPI 独占模式（否则回退共享）。
    #[cfg(windows)]
    exclusive: bool,
    ring: Vec<u8>,
    head: usize,
    tail: usize,
    written_frames: u64,
    target_ms: i64,
    measured_ms: i64,
    corrected_ms: i64,
    measured_hist: VecDeque<i64>,
    running: bool,
}

impl Inner {
    fn new(target_ms: i64) -> Self {
        Self {
            #[cfg(windows)]
            client: None,
            #[cfg(windows)]
            render: None,
            #[cfg(windows)]
            clock: None,
            #[cfg(windows)]
            fmt: MixFmt { rate: 0, ch: 0, bits: 0 },
            #[cfg(windows)]
            buffer_frames: 0,
            #[cfg(windows)]
            exclusive: false,
            ring: vec![0u8; RING_CAP],
            head: 0,
            tail: 0,
            written_frames: 0,
            target_ms: target_ms.clamp(120, 3000),
            measured_ms: -1,
            corrected_ms: 0,
            measured_hist: VecDeque::with_capacity(SYNC_HIST_LEN),
            running: false,
        }
    }

    fn avail(&self) -> usize {
        self.tail - self.head
    }

    fn push(&mut self, src: &[u8]) {
        let free = RING_CAP - self.avail();
        let n = src.len().min(free);
        let mut off = 0;
        while off < n {
            let at = (self.head + self.avail() + off) % RING_CAP;
            let chunk = (n - off).min(RING_CAP - at);
            self.ring[at..at + chunk].copy_from_slice(&src[off..off + chunk]);
            off += chunk;
        }
        self.tail += n;
    }

    fn push_silence(&mut self, bytes: usize) {
        let free = RING_CAP - self.avail();
        let n = bytes.min(free);
        let mut i = 0;
        while i < n {
            let at = (self.head + self.avail() + i) % RING_CAP;
            let chunk = (n - i).min(RING_CAP - at);
            self.ring[at..at + chunk].fill(0);
            i += chunk;
        }
        self.tail += n;
    }

    fn drop_bytes(&mut self, n: usize) {
        self.head = self.tail.min(self.head + n);
    }

    /// 清空待播环：关闭本机监听时丢弃残留帧，避免尾巴被引擎继续播出。
    fn clear_ring(&mut self) {
        self.head = 0;
        self.tail = 0;
        self.written_frames = 0;
        self.ring.fill(0);
        self.measured_hist.clear();
        self.measured_ms = -1;
        self.corrected_ms = 0;
    }

    /// 写入侧水位封顶：采集突发导致环积压超过「目标延迟 + 余量」时，丢弃最旧的
    /// 超出帧，避免环膨胀到 200ms 以上、本机明显晚于音箱。每秒一次的闭环纠偏太慢，
    /// 这里在入环路径上即时压水位。
    fn cap_to_target(&mut self, slack_ms: i64) {
        let rate = self.fmt.rate.max(1) as usize;
        if rate == 0 {
            return;
        }
        let max_ms = (self.target_ms.max(0) + slack_ms).min(MAX_RING_MS);
        let max_bytes = max_ms as usize * BYTES_PER_MS;
        let avail = self.avail();
        if avail > max_bytes {
            self.drop_bytes(avail - max_bytes);
        }
    }

    fn read(&mut self, dst: &mut [u8]) -> usize {
        let avail = self.avail();
        let n = avail.min(dst.len());
        if n == 0 {
            return 0;
        }
        let mut off = 0;
        while off < n {
            let at = (self.head + off) % RING_CAP;
            let chunk = (n - off).min(RING_CAP - at);
            dst[off..off + chunk].copy_from_slice(&self.ring[at..at + chunk]);
            off += chunk;
        }
        self.head += n;
        n
    }
}

/// 本机监听响度：应用内线性增益（0..=100 → 0.0..=1.0），不接管系统端点主音量。
/// 这样本机滑杆只影响本机旁路监听，不会改动系统主音量，也不和音箱音量耦合。

pub struct LocalMonitor {
    inner: Arc<Mutex<Inner>>,
    stop: Arc<AtomicBool>,
    feeder: Mutex<Option<std::thread::JoinHandle<()>>>,
    active: Arc<AtomicBool>,
    gain: Arc<Mutex<f32>>,
}

impl LocalMonitor {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner::new(1000))),
            stop: Arc::new(AtomicBool::new(false)),
            feeder: Mutex::new(None),
            active: Arc::new(AtomicBool::new(false)),
            gain: Arc::new(Mutex::new(1.0)),
        }
    }

    /// 打开 WASAPI 渲染端并启动喂送线程；失败返回 false，不影响投送主链路。
    pub fn start(&self, target_ms: i64) -> bool {
        if self.active.load(Ordering::Relaxed) {
            self.set_target_ms(target_ms);
            return true;
        }
        // 上一次 close 把 stop 置位；再次启动前必须复位，否则喂送线程一进来就退出。
        self.stop.store(false, Ordering::Relaxed);
        #[cfg(not(windows))]
        {
            let _ = target_ms;
            return false;
        }
        #[cfg(windows)]
        {
            let opened = (|| -> Result<()> {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    let enumerator: IMMDeviceEnumerator =
                        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                    let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
                    let probe: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
                    let fmt_ptr = probe.GetMixFormat()?;
                    if fmt_ptr.is_null() {
                        return Err(windows::core::Error::new(
                            windows::Win32::Foundation::ERROR_INVALID_DATA.into(),
                            "GetMixFormat 返回空",
                        ));
                    }
                    let fmt = *fmt_ptr;
                    let (fmt_rate, fmt_ch, fmt_bits) =
                        (fmt.nSamplesPerSec, fmt.nChannels, fmt.wBitsPerSample);

                    // 优先 WASAPI 独占：绕过共享混音引擎，把渲染缓冲压到最低；
                    // 设备被占用 / 原生格式不匹配时自动回退共享，保证可出声。
                    let excl = probe.Initialize(
                        AUDCLNT_SHAREMODE_EXCLUSIVE,
                        0,
                        400_000, // 40ms 独占缓冲请求
                        0,
                        fmt_ptr,
                        None,
                    );
                    let (client, exclusive) = match excl {
                        Ok(()) => (probe, true),
                        Err(e) => {
                            logw!("独占渲染被拒（{e}），回退共享模式");
                            let c: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
                            c.Initialize(
                                AUDCLNT_SHAREMODE_SHARED,
                                0,
                                2_000_000,
                                0,
                                fmt_ptr,
                                None,
                            )?;
                            (c, false)
                        }
                    };
                    let render: IAudioRenderClient = client.GetService()?;
                    let clock: IAudioClock = client.GetService()?;
                    // 引擎实际缓冲帧数：单次 GetBuffer 不能超过这个值，否则报 AUDCLNT_E_BUFFER_TOO_LARGE。
                    let buffer_frames = client.GetBufferSize().unwrap_or(0);
                    logi!(
                        "本机监听渲染：{} 缓冲 {buffer_frames} 帧 @{fmt_rate}Hz {fmt_ch}ch {fmt_bits}bit",
                        if exclusive { "独占" } else { "共享" },
                    );
                    client.Start()?;

                    let mut g = self.inner.lock().unwrap();
                    g.client = Some(ComSend(client));
                    g.render = Some(ComSend(render));
                    g.clock = Some(ComSend(clock));
                    g.fmt = MixFmt {
                        rate: fmt.nSamplesPerSec,
                        ch: fmt.nChannels,
                        bits: fmt.wBitsPerSample,
                    };
                    g.buffer_frames = buffer_frames;
                    g.exclusive = exclusive;
                    g.target_ms = target_ms.clamp(120, 3000);
                    g.running = true;
                    // 先灌一段静音，让本机一开始就欠着音箱那部分延迟。
                    let pad = (RING_CAP / 2).min(g.target_ms as usize * BYTES_PER_MS);
                    g.push_silence(pad);
                    Ok(())
                }
            })();

            if let Err(e) = opened {
                logw!("本机监听启动失败：{e}");
                return false;
            }

            let inner = self.inner.clone();
            let stop = self.stop.clone();
            let handle = std::thread::Builder::new()
                .name("local-monitor".into())
                .spawn(move || feeder_loop(inner, stop))
                .expect("spawn local monitor");
            *self.feeder.lock().unwrap() = Some(handle);
            self.active.store(true, Ordering::Relaxed);
            logi!("本机监听 on target={}ms", target_ms);
            true
        }
    }

    /// 运行期改目标延迟：只更新目标，由闭环 tick 小步补/删收敛，避免目标跳变时
    /// 一次性大段插入静音或丢帧造成可听爆点。
    pub fn set_target_ms(&self, ms: i64) {
        let v = ms.clamp(120, 3000);
        let mut g = self.inner.lock().unwrap();
        g.target_ms = v;
    }

    /// 采集线程旁路写入：只入环，绝不阻塞采集。响度按应用内增益线性衰减，不碰系统主音量。
    pub fn write_i16(&self, samples: &[i16]) {
        if !self.active.load(Ordering::Relaxed) {
            return;
        }
        let gain = self.gain.lock().map(|g| *g).unwrap_or(1.0);
        let mut bytes: Vec<u8> = Vec::with_capacity(samples.len() * 2);
        for &s in samples {
            let v = (s as f32 * gain).clamp(-32768.0, 32767.0) as i16;
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        if let Ok(mut g) = self.inner.lock() {
            g.cap_to_target(60);
            g.push(&bytes);
        }
    }

    pub fn set_level(&self, pct: u8) {
        let gain = (pct.clamp(0, 100) as f32 / 100.0).clamp(0.0, 1.0);
        if let Ok(mut g) = self.gain.lock() {
            *g = gain;
        }
    }

    /// 兼容旧调用：本机响度只写应用内增益，不再接管系统端点主音量。
    pub fn take_over_volume(&self, pct: u8) {
        self.set_level(pct);
    }

    pub fn close(&self) {
        if !self.active.swap(false, Ordering::Relaxed) {
            logw!("本机监听关闭被跳过：已处于关闭态");
            return;
        }
        logi!("本机监听关闭：开始断开渲染客户端");
        // 第一步：先停渲染客户端、断开引擎继续拉取，避免残留缓冲被接着播。
        #[cfg(windows)]
        {
            if let Ok(mut g) = self.inner.lock() {
                if let Some(c) = g.client.take() {
                    match unsafe { c.0.Stop() } {
                        Ok(()) => logi!("本机监听：渲染客户端已 Stop"),
                        Err(e) => logw!("本机监听 Stop 渲染客户端失败：{e}"),
                    }
                }
                g.render = None;
                g.clock = None;
            }
        }
        // 第二步：通知并等待喂送线程退出，再清空待播环与状态。
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.feeder.lock().unwrap().take() {
            let _ = h.join();
        }
        if let Ok(mut g) = self.inner.lock() {
            g.clear_ring();
            g.running = false;
        }
        // 第三步：未接管系统主音量，无需还原；增益保持原值即可。
        logi!("本机监听关闭完成");
    }

    pub fn measured_ms(&self) -> i64 {
        self.inner.lock().map(|g| g.measured_ms).unwrap_or(-1)
    }

    pub fn target_ms(&self) -> i64 {
        self.inner.lock().map(|g| g.target_ms).unwrap_or(-1)
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    #[cfg(windows)]
    pub fn is_exclusive(&self) -> bool {
        self.inner.lock().map(|g| g.exclusive).unwrap_or(false)
    }

    #[cfg(not(windows))]
    pub fn is_exclusive(&self) -> bool {
        false
    }
}

impl Default for LocalMonitor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(windows)]
fn feeder_loop(inner: Arc<Mutex<Inner>>, stop: Arc<AtomicBool>) {
    let mut chunk = vec![0u8; CHUNK];
    let mut last_check = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        // 环内只保留一个很小的安全水位（min_hold）用于抗采集抖动；目标延迟水位由
        // 每秒闭环补静音 / 丢帧收敛。原先要求常驻整段 target 水位才播，一旦采集短暂
        // 欠载，环内帧数跌破目标就整段空等，表现为本机断续 / 偶发无声。
        let (avail_frames, min_hold) = {
            let g = inner.lock().unwrap();
            let rate = g.fmt.rate.max(1) as u64;
            let avail = (g.avail() / 4) as u64;
            let min_hold = (80u64 * rate / 1000).max(256);
            (avail, min_hold)
        };
        let play_frames = avail_frames.saturating_sub(min_hold);
        if play_frames == 0 {
            std::thread::sleep(Duration::from_millis(4));
        } else {
            let want = (play_frames as usize).min(256);
            let n = inner
                .lock()
                .map(|mut g| g.read(&mut chunk[..want * 4]))
                .unwrap_or(0);
            if n > 0 {
                if let Err(e) = render_chunk(&inner, &chunk[..n]) {
                    loge!("本机监听写入失败：{e}");
                    break;
                }
            }
        }

        let now = Instant::now();
        if now - last_check >= Duration::from_secs(1) {
            last_check = now;
            sync_tick(&inner);
        }
    }
}

#[cfg(windows)]
fn render_chunk(inner: &Arc<Mutex<Inner>>, data: &[u8]) -> Result<()> {
    let mut g = inner.lock().unwrap();
    let Some(render) = g.render.as_ref() else {
        return Ok(());
    };
    let (rate, ch, bits) = (g.fmt.rate, g.fmt.ch, g.fmt.bits);
    if rate == 0 || ch == 0 {
        return Ok(());
    }
    let ch = ch as usize;
    // 源始终是交错 i16 立体声：每帧 4 字节。帧数由源数据推导，不能按目标位深除。
    let total_frames = data.len() / 4;
    if total_frames == 0 {
        return Ok(());
    }
    let mut written: u64 = 0;
    let mut off_frames = 0usize;
    while off_frames < total_frames {
        // 每批前刷新待播 padding，重算当前可用帧数（引擎排空节奏会变）。
        let padding = g
            .client
            .as_ref()
            .and_then(|c| unsafe { c.0.GetCurrentPadding().ok() })
            .unwrap_or(0) as usize;
        let cap = g.buffer_frames.saturating_sub(padding as u32) as usize;
        if cap == 0 {
            // 引擎缓冲已满，剩余帧留给下一轮 feeder 排空。
            break;
        }
        let mut frames = cap.min(total_frames - off_frames).min(256);
        let src = &data[off_frames * 4..off_frames * 4 + frames * 4];
        unsafe {
            let si16: &[i16] =
                std::slice::from_raw_parts(src.as_ptr() as *const i16, src.len() / 2);
            let buf = match render.0.GetBuffer(frames as u32) {
                Ok(b) => b,
                Err(e) => {
                    // 可用帧数瞬时不足：帧数减半重试一次；仍失败则跳过本批。
                    if frames > 32 {
                        frames /= 2;
                        match render.0.GetBuffer(frames as u32) {
                            Ok(b) => b,
                            Err(e2) => {
                                logw!(
                                    "本机监听 GetBuffer 跳过 {frames} 帧: 0x{:08X}",
                                    e2.code().0 as u32
                                );
                                off_frames += frames;
                                continue;
                            }
                        }
                    } else {
                        logw!(
                            "本机监听 GetBuffer 跳过 {frames} 帧: 0x{:08X}",
                            e.code().0 as u32
                        );
                        off_frames += frames;
                        continue;
                    }
                }
            };
            match bits {
                32 => {
                    // f32 混音格式：i16 → f32 归一化；单声道取左右均值。
                    let out = std::slice::from_raw_parts_mut(buf as *mut f32, frames * ch);
                    for f in 0..frames {
                        let l = si16[f * 2] as f32 / 32768.0;
                        let r = si16[f * 2 + 1] as f32 / 32768.0;
                        if ch == 1 {
                            out[f] = (l + r) * 0.5;
                        } else {
                            out[f * 2] = l;
                            out[f * 2 + 1] = r;
                        }
                    }
                }
                16 => {
                    let out = std::slice::from_raw_parts_mut(buf as *mut i16, frames * ch);
                    for f in 0..frames {
                        let l = si16[f * 2];
                        let r = si16[f * 2 + 1];
                        if ch == 1 {
                            out[f] = (l + r) / 2;
                        } else {
                            out[f * 2] = l;
                            out[f * 2 + 1] = r;
                        }
                    }
                }
                other => {
                    // 24bit 等少见格式：按静音释放，避免位深错位写花。
                    logw!("本机监听不支持 {other}bit 混音格式，该帧按静音播出");
                    let _ = render.0.ReleaseBuffer(frames as u32, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32);
                    written += frames as u64;
                    off_frames += frames;
                    continue;
                }
            }
            if let Err(e) = render.0.ReleaseBuffer(frames as u32, 0) {
                logw!("本机监听 ReleaseBuffer: 0x{:08X}", e.code().0 as u32);
            }
        }
        written += frames as u64;
        off_frames += frames;
    }
    g.written_frames += written;
    Ok(())
}

#[cfg(windows)]
fn sync_tick(inner: &Arc<Mutex<Inner>>) {
    let mut g = inner.lock().unwrap();
    let Some(_clock) = &g.clock else {
        return;
    };
    // 本机延迟只由自研环形缓冲承担：共享轨道缓冲被引擎实时排空、留不住延迟，
    // 且 IAudioClock 的全局位置与本会话写入帧数口径错位，不能拿来算排队余量。
    let ring_frames = (g.avail() / 4) as u64;
    let raw_ms = (ring_frames * 1000 / g.fmt.rate as u64) as i64;

    // 滑动平均，抑制采集突发造成的水位抖动。
    if g.measured_hist.len() == SYNC_HIST_LEN {
        g.measured_hist.pop_front();
    }
    g.measured_hist.push_back(raw_ms);
    let measured: i64 = g.measured_hist.iter().sum::<i64>() / g.measured_hist.len() as i64;
    g.measured_ms = measured;

    let err = g.target_ms - measured;
    // 自适应步长：偏差小用细步长防过冲；偏差大按误差 1/4 走、单拍不超上限。
    let step = if err.abs() < 40 {
        SYNC_STEP_FINE_MS
    } else {
        SYNC_STEP_MAX_MS.min(err.abs() / 4).max(SYNC_STEP_MS)
    };
    if err > SYNC_TOLERANCE_MS {
        let add = step.min(err);
        g.push_silence((add * BYTES_PER_MS as i64) as usize);
        g.corrected_ms += add;
    } else if err < -SYNC_TOLERANCE_MS {
        let cut = step.min(-err);
        g.drop_bytes((cut * BYTES_PER_MS as i64) as usize);
        g.corrected_ms -= cut;
    }
    logi!(
        "sync measured={measured}ms target={}ms err={err}ms corrected={}ms (ring={} buf={}@{})",
        g.target_ms,
        g.corrected_ms,
        ring_frames,
        g.buffer_frames,
        g.fmt.rate
    );
}
