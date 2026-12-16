//! 投送会话的宿主线程：负责建连、喂 AU、轮询统计、处理命令。
//!
//! UI 线程只通过 `Handle` 发命令、读快照，不直接碰 core。
//!
//! Copyright (c) 2026 a14250。本文件为 cozyting Fork 修改模块，
//! 基于 JasirVoriya/cozyting (AGPL-3.0-only)，以 AGPL-3.0-only 授权。

use cozyting_core::control::SourceIdentity;
use cozyting_core::session::{CastConfig, CastSession, ChannelSource, ReceiverStats};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::audio::{self, AudioSource, AudioStatus, LocalMonitor, PlayerState, ProbeShared};
use crate::logs::{loge, logi, logw};

#[derive(Clone)]
pub struct ReceiverRow {
    pub ip: String,
    pub phase: String,
    pub latency_ms: Option<i64>,
    #[allow(dead_code)]
    pub aus: u64,
    pub error: Option<String>,
}

#[derive(Default, Clone)]
pub struct CastStatus {
    pub phase: String,
    pub error: String,
    pub receivers: Vec<ReceiverRow>,
    pub delay_ms: i64,
    pub elapsed_s: u64,
    pub volume: u8,
    /// 编码码率（kbps）
    pub bitrate_kbps: u32,
    /// 本机同步出声状态
    pub monitor_active: bool,
    pub monitor_measured_ms: i64,
    pub monitor_target_ms: i64,
    pub monitor_exclusive: bool,
    /// 本机扬声器实测延迟 ms；-1 = 尚未测得。
    pub probe_local_ms: i64,
    pub probe_local_state: String,
    /// 音箱实测延迟 ms；-1 = 尚未测得。
    pub probe_speaker_ms: i64,
    pub probe_speaker_state: String,
    /// 手动对齐微调 ms（正=本机延后，负=本机提前）。
    pub manual_offset: i64,
}

pub enum Cmd {
    SetVolume(u8),
    SetMonitor(bool),
    SetMonitorLevel(u8),
    AddReceiver(Ipv4Addr),
    RemoveReceiver(Ipv4Addr),
    SetManualOffset(i64),
    /// 单台设备独立音量（ip + 0..=100）。
    SetReceiverVolume(Ipv4Addr, u8),
    /// 单台设备独立延迟微调（ip + ms，正=延后，负=提前，范围 −1000..1000）。
    SetReceiverDelay(Ipv4Addr, i32),
}

pub struct Handle {
    pub cmd_tx: Sender<Cmd>,
    pub stop: Arc<AtomicBool>,
    pub status: Arc<Mutex<CastStatus>>,
    pub audio: Arc<Mutex<AudioStatus>>,
    #[allow(dead_code)]
    pub monitor: Arc<Mutex<LocalMonitor>>,
    #[allow(dead_code)]
    pub probe: Arc<ProbeShared>,
    pub manual_offset: Arc<AtomicI64>,
    /// 投送线程退出通知：拆流（WFD TEARDOWN + CLOSE）走完才发。
    done_rx: Arc<Mutex<Receiver<()>>>,
}

impl Handle {
    pub fn stop_now(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.cmd_tx.send(Cmd::SetVolume(0)); // 唤醒控制线程
    }

    /// 停止并**等拆流真正走完**（协议 TEARDOWN/CLOSE 已发、TCP 已断、音箱已释放）。
    ///
    /// 不等的后果已在真机复现：进程随即退出，拆流没发出去，音箱停在 mirroring 态，
    /// 手机自带 MiPlay 投送就搜不到它。返回 true = 线程确认退出；false = 超时。
    pub fn stop_blocking(&self, timeout: Duration) -> bool {
        self.stop_now();
        let rx = self.done_rx.clone();
        let done = match rx.lock() {
            Ok(r) => r.recv_timeout(timeout).is_ok(),
            Err(_) => false,
        };
        done
    }
    pub fn set_volume(&self, v: u8) {
        let _ = self.cmd_tx.send(Cmd::SetVolume(v));
    }
    /// 单独设置某一台音箱音量（运行期热下发）。
    pub fn set_receiver_volume(&self, ip: Ipv4Addr, v: u8) {
        let _ = self.cmd_tx.send(Cmd::SetReceiverVolume(ip, v));
    }
    /// 单独微调某一台音箱延迟（运行期热下发，正=延后，负=提前）。
    pub fn set_receiver_delay(&self, ip: Ipv4Addr, ms: i32) {
        let _ = self.cmd_tx.send(Cmd::SetReceiverDelay(ip, ms));
    }
    pub fn set_monitor(&self, on: bool) {
        let _ = self.cmd_tx.send(Cmd::SetMonitor(on));
    }
    pub fn set_monitor_level(&self, v: u8) {
        let _ = self.cmd_tx.send(Cmd::SetMonitorLevel(v));
    }
    /// 手动对齐微调：正=本机延后，负=本机提前（ms）。
    pub fn set_manual_offset(&self, ms: i64) {
        self.manual_offset.store(ms.clamp(-200, 200), Ordering::SeqCst);
        let _ = self.cmd_tx.send(Cmd::SetManualOffset(ms));
    }
    /// 运行期把一台音箱热加入正在投送的会话（late-join）。
    pub fn add_receiver(&self, ip: Ipv4Addr) {
        let _ = self.cmd_tx.send(Cmd::AddReceiver(ip));
    }
    /// 运行期把一台音箱从会话里热退出。
    pub fn remove_receiver(&self, ip: Ipv4Addr) {
        let _ = self.cmd_tx.send(Cmd::RemoveReceiver(ip));
    }
    pub fn snapshot(&self) -> CastStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
    pub fn audio_snapshot(&self) -> AudioStatus {
        self.audio.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

/// 延迟档位（对应 Android `LatencyModePreset`）：0=标准自动，其余为固定 ms。
pub const DELAY_PRESETS: [(i64, &str); 4] = [
    (0, "标准"),
    (400, "均衡"),
    (250, "低延迟"),
    (150, "极速"),
];

pub fn start(
    ips: Vec<Ipv4Addr>,
    volume: u8,
    stereo: bool,
    monitor_on: bool,
    monitor_level: u8,
    delay_ms: i64,
    bitrate_kbps: u32,
    manual_offset: i64,
    probe: Arc<ProbeShared>,
    source: AudioSource,
    player: Arc<Mutex<PlayerState>>,
) -> Handle {
    let stop = Arc::new(AtomicBool::new(false));
    let status = Arc::new(Mutex::new(CastStatus {
        phase: "连接中".into(),
        ..Default::default()
    }));
    let audio_status = Arc::new(Mutex::new(AudioStatus::default()));
    let monitor = Arc::new(Mutex::new(LocalMonitor::new()));
    let manual_offset = Arc::new(AtomicI64::new(manual_offset.clamp(-200, 200)));
    let (cmd_tx, cmd_rx) = channel::<Cmd>();
    let (done_tx, done_rx) = channel::<()>();

    {
        let (status, audio_status, stop, monitor, manual_offset) = (
            status.clone(),
            audio_status.clone(),
            stop.clone(),
            monitor.clone(),
            manual_offset.clone(),
        );
        let probe = probe.clone();
        let player = player.clone();
        // 通道槽位即发送端队列等待：槽位过大时解码全速灌队列，每条 AU 要等约整段槽位时长
        // 才被发出，端到端队列等待被抬高。16 槽 ≈ 341ms 平滑缓冲，靠阻塞背压拖住解码节奏。
        let (au_tx, au_rx) = sync_channel::<cozyting_core::session::CapturedAu>(16);
        audio::spawn(
            au_tx,
            stop.clone(),
            audio_status.clone(),
            Some(monitor.clone()),
            Some(probe.clone()),
            bitrate_kbps * 1000,
            source,
            Some(player.clone()),
        );
        // 麦克风采集线程由 App 级常驻（未投送也保留），这里不再随会话启停。
        std::thread::Builder::new()
            .name("airplay-cast".into())
            .spawn(move || {
                run_session(
                    ips,
                    volume,
                    stereo,
                    monitor_on,
                    monitor_level,
                    delay_ms,
                    bitrate_kbps,
                    au_rx,
                    cmd_rx,
                    stop,
                    status,
                    audio_status,
                    monitor,
                    probe,
                    manual_offset,
                    player,
                );
                // 拆流走完再通知：stop_blocking 就是等这一下。
                let _ = done_tx.send(());
            })
            .expect("spawn cast thread");
    }

    Handle {
        cmd_tx,
        stop,
        status,
        audio: audio_status,
        monitor,
        probe,
        manual_offset,
        done_rx: Arc::new(Mutex::new(done_rx)),
    }
}

/// 按 IP 逐台给音箱补拆流（新建控制连接 + WFD TEARDOWN/CLOSE，不 OPEN、不重开会话）。
///
/// 用来兜住「会话句柄已经没了」的场景：程序崩溃、被强杀、建连半途失败。
/// 返回 core 的 `ok=…/fail=…` 摘要。
pub fn teardown(ips: &[Ipv4Addr]) -> String {
    if ips.is_empty() {
        return "ok=\tfail=".into();
    }
    let list = ips.iter().map(|ip| ip.to_string()).collect::<Vec<_>>().join(",");
    logi!("补拆流：{list}");
    let r = cozyting_core::engine::teardown_ips_tsv(&list);
    if r.contains("fail=") && !r.split("fail=").nth(1).unwrap_or("").trim().is_empty() {
        logw!("补拆流有未确认项：{r}");
    } else {
        logi!("补拆流完成：{r}");
    }
    r
}

#[allow(clippy::too_many_arguments)]
fn run_session(
    ips: Vec<Ipv4Addr>,
    volume: u8,
    stereo: bool,
    monitor_on: bool,
    monitor_level: u8,
    delay_ms: i64,
    bitrate_kbps: u32,
    au_rx: std::sync::mpsc::Receiver<cozyting_core::session::CapturedAu>,
    cmd_rx: Receiver<Cmd>,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<CastStatus>>,
    audio_status: Arc<Mutex<AudioStatus>>,
    monitor: Arc<Mutex<LocalMonitor>>,
    probe: Arc<ProbeShared>,
    manual_offset: Arc<AtomicI64>,
    _player: Arc<Mutex<PlayerState>>,
) {
    let mut identity = SourceIdentity::default();
    identity.source_name = "AirPlay".into();
    identity.ref_function = if ips.len() > 1 {
        "multi_room".into()
    } else {
        "single_room".into()
    };

    // 延迟档位：0 = 跟随 WiFi 自动；否则用固定值。
    let (delay_us, freq) = if delay_ms <= 0 {
        cozyting_core::netinfo::auto_playback_delay_us()
    } else {
        (delay_ms * 1000, None)
    };
    logi!(
        "开始建连：{} 台设备，目标延迟 {}ms（WiFi {}）",
        ips.len(),
        delay_us / 1000,
        freq.map(|f| format!("{f}"))
            .unwrap_or_else(|| "未知".into())
    );

    // 立体声组：按勾选顺序，第一台左、第二台右（1=左，2=右）。
    let mut channels = std::collections::HashMap::new();
    if stereo {
        for (idx, ip) in ips.iter().take(2).enumerate() {
            channels.insert(*ip, (idx + 1) as u8);
        }
        logi!("立体声组：{:?}", channels);
    }

    let cfg = CastConfig {
        identity,
        channels,
        playback_delay_us: delay_us,
        premute: None,
        volume_after_play: Some(volume),
        heartbeat_timeout: Duration::from_secs(15),
        auto_reconnect: true,
        auth: cozyting_core::session::AuthMode::Auto,
        ..Default::default()
    };

    // 本机同步出声：按档位延迟起步；失败只记日志，不影响投送。
    // 标准自动档本机目标与音箱自动起播延迟一致（800/1000ms），不再写死 400ms，
    // 否则本机比音箱早约 600ms，两路明显错位。
    if monitor_on {
        let base = if delay_ms > 0 { delay_ms } else { delay_us / 1000 };
        let target = base.clamp(120, 3000);
        if let Ok(m) = monitor.lock() {
            if m.start(target) {
                m.take_over_volume(monitor_level);
                if let Ok(mut s) = status.lock() {
                    s.monitor_active = true;
                    s.monitor_target_ms = target;
                    s.monitor_exclusive = m.is_exclusive();
                }
            }
        }
    }

    let t0 = Instant::now();
    let started = CastSession::start(&ips, Box::new(ChannelSource(au_rx)), cfg);
    match started {
        Ok((session, initial)) => {
            logi!("连接就绪 {}ms", t0.elapsed().as_millis());
            if let Ok(mut s) = status.lock() {
                s.phase = "投送中".into();
                s.delay_ms = delay_us / 1000;
                s.receivers = initial.iter().map(row_of).collect();
                s.volume = volume;
                s.bitrate_kbps = bitrate_kbps;
            }
            let mut last_stat = Instant::now();
            let mut vol = volume;
            loop {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                match cmd_rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(Cmd::SetVolume(v)) => {
                        if v != vol && stop.load(Ordering::SeqCst) == false {
                            vol = v;
                            let res = session.set_volume(None, v);
                            for (ip, r) in res {
                                match r {
                                    Ok(ack) => logi!("{ip} 音量设为 {v}（ACK {ack}）"),
                                    Err(e) => logw!("{ip} 音量设置失败：{e}"),
                                }
                            }
                            if let Ok(mut s) = status.lock() {
                                s.volume = v;
                            }
                        }
                    }
                    Ok(Cmd::SetMonitor(on)) => {
                        if let Ok(m) = monitor.lock() {
                            if on {
                                let status_delay = status.lock().map(|s| s.delay_ms).unwrap_or(0);
                                // 标准自动档（delay_ms=0）跟随音箱自动起播延迟，不再写死 400ms。
                                let target = if status_delay > 0 { status_delay } else { delay_us / 1000 };
                                if m.start(target) {
                                    m.take_over_volume(monitor_level);
                                }
                            } else {
                                m.close();
                            }
                            if let Ok(mut s) = status.lock() {
                                s.monitor_active = m.is_active();
                                s.monitor_measured_ms = m.measured_ms();
                                s.monitor_target_ms = m.target_ms();
                                s.monitor_exclusive = m.is_exclusive();
                            }
                        }
                    }
                    Ok(Cmd::SetMonitorLevel(v)) => {
                        if let Ok(m) = monitor.lock() {
                            m.set_level(v);
                        }
                    }
                    Ok(Cmd::SetReceiverVolume(ip, v)) => {
                        let res = session.set_volume(Some(ip), v);
                        for (rip, r) in res {
                            match r {
                                Ok(ack) => logi!("{rip} 独立音量 {v}（ACK {ack}）"),
                                Err(e) => logw!("{rip} 独立音量设置失败：{e}"),
                            }
                        }
                    }
                    Ok(Cmd::SetReceiverDelay(ip, ms)) => {
                        match session.set_receiver_delay_offset(ip, ms) {
                            Ok(()) => logi!("{ip} 延迟微调 {ms}ms"),
                            Err(e) => logw!("{ip} 延迟微调失败：{e}"),
                        }
                    }
                    Ok(Cmd::AddReceiver(ip)) => {
                        match session.add_receiver(ip) {
                            Ok(st) => logi!("{ip} 已加入投送（{phase}）", phase = st.phase),
                            Err(e) => logw!("{ip} 加入失败：{e}"),
                        }
                        // 立即刷新一次接收方快照，不等 500ms 统计周期。
                        let stats = session.stats();
                        if let Ok(mut s) = status.lock() {
                            s.receivers = stats.iter().map(row_of).collect();
                        }
                    }
                    Ok(Cmd::RemoveReceiver(ip)) => {
                        session.remove_receiver(ip);
                        logi!("{ip} 已退出投送");
                        let stats = session.stats();
                        if let Ok(mut s) = status.lock() {
                            s.receivers = stats.iter().map(row_of).collect();
                        }
                    }
                    Ok(Cmd::SetManualOffset(ms)) => {
                        let v = ms.clamp(-200, 200);
                        manual_offset.store(v, Ordering::SeqCst);
                        logi!("手动对齐微调：{v}ms");
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }

                if last_stat.elapsed() >= Duration::from_millis(500) {
                    last_stat = Instant::now();
                    let stats = session.stats();
                    // 延迟分解诊断：est=入队→协议播放点；ahead=相对墙钟的播放超前量。
                    // est 大而 ahead 小 → 发送端队列等待（capture 偏旧）；两者都大 → 播放超前堆积。
                    for r in &stats {
                        logi!(
                            "延迟分解 {}: est={}ms ahead={}ms off={}µs pts={}µs cap={}µs aus={}",
                            r.ip,
                            r.latency_e2e_est_ms.map(|v| v.to_string()).unwrap_or_else(|| "—".into()),
                            r.latency_schedule_ahead_ms.map(|v| v.to_string()).unwrap_or_else(|| "—".into()),
                            r.time_offset_us.unwrap_or(0),
                            r.last_pts_us.unwrap_or(0),
                            r.last_capture_us.unwrap_or(0),
                            r.aus_written,
                        );
                    }
                    let audio = audio_status.lock().map(|s| s.clone()).unwrap_or_default();
                    if let Ok(mut s) = status.lock() {
                        s.receivers = stats.iter().map(row_of).collect();
                        s.elapsed_s = t0.elapsed().as_secs();
                        if !audio.error.is_empty() {
                            s.error = audio.error.clone();
                        }
                        let alive = stats.iter().any(|r| r.phase.contains("播放"));
                        if !alive && !stats.is_empty() {
                            s.phase = "重连中".into();
                        } else if alive {
                            s.phase = "投送中".into();
                        }
                    }
                    // 本机监听对齐基准：优先麦克风实测；否则用配置档位延迟（标准自动与
                    // 音箱自动起播延迟一致，800/1000ms）。不跟随 core 的 e2e 估计——它含
                    // 内容龄 / PTS 滞后，运行期虚高，会把本机环形缓冲堆到近 1 秒，错位重叠。
                    let probe_target = probe.target_ms();
                    if let Ok(m) = monitor.lock() {
                        if m.is_active() {
                            let base = if probe_target > 0 {
                                probe_target
                            } else if delay_ms > 0 {
                                delay_ms
                            } else {
                                delay_us / 1000
                            };
                            let off = manual_offset.load(Ordering::SeqCst);
                            let target = Some((base + off).clamp(80, 3000));
                            if let Some(t) = target {
                                m.set_target_ms(t);
                            }
                            if let Ok(mut s) = status.lock() {
                                s.monitor_measured_ms = m.measured_ms();
                                s.monitor_target_ms = m.target_ms();
                                s.monitor_active = true;
                                s.monitor_exclusive = m.is_exclusive();
                            }
                        }
                    }
                    if let Ok(mut s) = status.lock() {
                        s.probe_local_ms = probe.local_ms();
                        s.probe_local_state = probe.local_state();
                        s.probe_speaker_ms = probe.speaker_ms();
                        s.probe_speaker_state = probe.speaker_state();
                        s.manual_offset = manual_offset.load(Ordering::SeqCst);
                    }
                    if let Some(bad) = stats.iter().find(|r| r.error.is_some()) {
                        logw!("{} 异常：{}", bad.ip, bad.error.clone().unwrap_or_default());
                    }
                }

                if !session.is_running() {
                    logw!("会话已结束");
                    break;
                }
            }
            session.stop();
        }
        Err(e) => {
            // 建连被打断（停止请求已置位，或采集源在 prewarm 结束）按“已停止”处理，不弹失败错误；
            // 其余才是真正的建连失败。
            let msg = e.to_string();
            let aborted = stop.load(Ordering::SeqCst) || msg.contains("source ended");
            loge!("建连{}：{msg}", if aborted { "中断" } else { "失败" });
            if let Ok(mut s) = status.lock() {
                if aborted {
                    s.phase = "已停止".into();
                } else {
                    s.phase = "失败".into();
                }
                s.error = msg;
            }
        }
    }

    // 退出前关闭本机监听，还原系统音量。
    if let Ok(m) = monitor.lock() {
        m.close();
    }
    stop.store(true, Ordering::SeqCst);
    if let Ok(mut s) = status.lock() {
        if s.phase != "失败" {
            s.phase = "已停止".into();
        }
        s.monitor_active = false;
    }
    logi!("投送线程退出");
}

fn row_of(r: &ReceiverStats) -> ReceiverRow {
    ReceiverRow {
        ip: r.ip.clone(),
        phase: r.phase.clone(),
        latency_ms: r.latency_e2e_est_ms,
        aus: r.aus_written,
        error: r.error.clone(),
    }
}

/// 后台扫一台设备，供 UI 边扫边刷新。
pub fn discover(timeout: Duration) -> Vec<(String, String, Ipv4Addr)> {
    match cozyting_core::discovery::browse(Ipv4Addr::UNSPECIFIED, timeout) {
        Ok(list) => list
            .into_iter()
            .filter_map(|s| {
                let ip = s.ipv4?;
                Some((s.display_name(), s.model().unwrap_or_default(), ip))
            })
            .collect(),
        Err(e) => {
            loge!("设备发现失败：{e}");
            Vec::new()
        }
    }
}

/// 未用的分支占位，保持 TryRecvError 引用（防未用告警）。
pub fn _silence(_: TryRecvError) {}
