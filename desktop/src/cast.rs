//! 投送会话的宿主线程：负责建连、喂 AU、轮询统计、处理命令。
//!
//! UI 线程只通过 `Handle` 发命令、读快照，不直接碰 core。

use cozyting_core::control::SourceIdentity;
use cozyting_core::session::{CastConfig, CastSession, ChannelSource, ReceiverStats};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::audio::{self, AudioStatus};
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
}

pub enum Cmd {
    SetVolume(u8),
}

pub struct Handle {
    pub cmd_tx: Sender<Cmd>,
    pub stop: Arc<AtomicBool>,
    pub status: Arc<Mutex<CastStatus>>,
    pub audio: Arc<Mutex<AudioStatus>>,
}

impl Handle {
    pub fn stop_now(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.cmd_tx.send(Cmd::SetVolume(0)); // 唤醒控制线程
    }
    pub fn set_volume(&self, v: u8) {
        let _ = self.cmd_tx.send(Cmd::SetVolume(v));
    }
    pub fn snapshot(&self) -> CastStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
    pub fn audio_snapshot(&self) -> AudioStatus {
        self.audio.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

pub fn start(ips: Vec<Ipv4Addr>, volume: u8, stereo: bool) -> Handle {
    let stop = Arc::new(AtomicBool::new(false));
    let status = Arc::new(Mutex::new(CastStatus {
        phase: "连接中".into(),
        ..Default::default()
    }));
    let audio_status = Arc::new(Mutex::new(AudioStatus::default()));
    let (cmd_tx, cmd_rx) = channel::<Cmd>();

    {
        let (status, audio_status, stop) = (status.clone(), audio_status.clone(), stop.clone());
        let (au_tx, au_rx) = sync_channel::<cozyting_core::session::CapturedAu>(48);
        audio::spawn(au_tx, stop.clone(), audio_status.clone());
        std::thread::Builder::new()
            .name("airplay-cast".into())
            .spawn(move || {
                run_session(ips, volume, stereo, au_rx, cmd_rx, stop, status, audio_status);
            })
            .expect("spawn cast thread");
    }

    Handle {
        cmd_tx,
        stop,
        status,
        audio: audio_status,
    }
}

fn run_session(
    ips: Vec<Ipv4Addr>,
    volume: u8,
    stereo: bool,
    au_rx: std::sync::mpsc::Receiver<cozyting_core::session::CapturedAu>,
    cmd_rx: Receiver<Cmd>,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<CastStatus>>,
    audio_status: Arc<Mutex<AudioStatus>>,
) {
    let mut identity = SourceIdentity::default();
    identity.source_name = "AirPlay".into();
    identity.ref_function = if ips.len() > 1 {
        "multi_room".into()
    } else {
        "single_room".into()
    };

    let (delay_us, freq) = cozyting_core::netinfo::auto_playback_delay_us();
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
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }

                if last_stat.elapsed() >= Duration::from_millis(500) {
                    last_stat = Instant::now();
                    let stats = session.stats();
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
            loge!("建连失败：{e}");
            if let Ok(mut s) = status.lock() {
                s.phase = "失败".into();
                s.error = format!("{e}");
            }
        }
    }

    stop.store(true, Ordering::SeqCst);
    if let Ok(mut s) = status.lock() {
        if s.phase != "失败" {
            s.phase = "已停止".into();
        }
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