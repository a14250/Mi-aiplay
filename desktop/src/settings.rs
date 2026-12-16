//! 全局记忆：把上一次的选择落盘到 `%APPDATA%\AirPlay\settings.ini`，重启后还原。
//!
//! 纯 std 手写 INI，不引入序列化依赖；字段都是标量 + 逗号分隔的 IP 列表。
//!
//! Copyright (c) 2026 a14250。本文件为 cozyting Fork 新增模块，
//! 基于 JasirVoriya/cozyting (AGPL-3.0-only)，以 AGPL-3.0-only 授权。

use crate::logs::logw;
use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::path::PathBuf;

pub struct Settings {
    /// 上一次勾选的设备 IP（含手动添加）。
    pub selected: Vec<Ipv4Addr>,
    /// 音箱音量 0..=100。
    pub volume: u8,
    /// 立体声组：前两台分左右。
    pub stereo: bool,
    /// 本机同步出声开关。
    pub monitor_on: bool,
    /// 本机监听音量 0..=100。
    pub monitor_level: u8,
    /// 延迟档位下标。
    pub delay_preset: usize,
    /// 编码码率 kbps。
    pub bitrate_kbps: u32,
    /// 上次窗口尺寸（宽/高，CSS 像素）。
    pub win_w: f32,
    pub win_h: f32,
    /// 手动对齐微调 ms：正值=本机再延后，负值=本机提前；范围 −200..=200。
    pub manual_offset: i32,
    /// 每台音箱独立音量：IP 字符串 → 0..=100。
    pub receiver_vol: BTreeMap<String, u8>,
    /// 每台音箱独立延迟微调：IP 字符串 → ms（正=延后，负=提前，−1000..1000）。
    pub receiver_delay: BTreeMap<String, i32>,
    /// 本地音乐文件夹路径。
    pub music_folder: String,
    /// 循环模式：0=关，1=列表循环，2=单曲循环。
    pub player_repeat: u8,
    /// 投送源：0=系统环回，1=本地音乐文件。
    pub player_source: u8,
    /// 当前曲目索引（-1 = 未选）。
    pub player_track: i32,
    /// 上次投送还没收尾的音箱 IP：进程崩溃/被杀时靠它下次启动补拆流。
    pub pending_teardown: Vec<Ipv4Addr>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            selected: Vec::new(),
            volume: 35,
            stereo: false,
            monitor_on: false,
            monitor_level: 70,
            delay_preset: 0,
            bitrate_kbps: 192,
            win_w: 900.0,
            win_h: 720.0,
            manual_offset: 0,
            receiver_vol: BTreeMap::new(),
            receiver_delay: BTreeMap::new(),
            music_folder: String::new(),
            player_repeat: 0,
            player_source: 0,
            player_track: -1,
            pending_teardown: Vec::new(),
        }
    }
}

fn path() -> PathBuf {
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("AirPlay").join("settings.ini")
}

impl Settings {
    pub fn load() -> Self {
        let mut s = Self::default();
        let Ok(text) = std::fs::read_to_string(path()) else {
            return s;
        };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let k = k.trim();
            let v = v.trim();
            match k {
                "volume" => s.volume = v.parse().unwrap_or(s.volume),
                "stereo" => s.stereo = v == "1",
                "monitor_on" => s.monitor_on = v == "1",
                "monitor_level" => s.monitor_level = v.parse().unwrap_or(s.monitor_level),
                "delay_preset" => s.delay_preset = v.parse().unwrap_or(s.delay_preset),
                "bitrate_kbps" => s.bitrate_kbps = v.parse().unwrap_or(s.bitrate_kbps),
                "win_w" => s.win_w = v.parse().unwrap_or(s.win_w),
                "win_h" => s.win_h = v.parse().unwrap_or(s.win_h),
                "manual_offset" => s.manual_offset = v.parse().unwrap_or(0),
                "receiver_vol" => {
                    s.receiver_vol = v
                        .split(',')
                        .filter_map(|kv| {
                            let (ip, pct) = kv.split_once(':')?;
                            Some((ip.trim().to_string(), pct.trim().parse::<u8>().ok()?.min(100)))
                        })
                        .collect();
                }
                "receiver_delay" => {
                    s.receiver_delay = v
                        .split(',')
                        .filter_map(|kv| {
                            let (ip, ms) = kv.split_once(':')?;
                            let ms = ms.trim().parse::<i32>().ok()?.clamp(-1000, 1000);
                            Some((ip.trim().to_string(), ms))
                        })
                        .collect();
                }
                "selected" => {
                    s.selected = v
                        .split(',')
                        .filter_map(|x| x.trim().parse::<Ipv4Addr>().ok())
                        .collect();
                }
                "music_folder" => s.music_folder = v.to_string(),
                "player_repeat" => s.player_repeat = v.parse().unwrap_or(0).min(2),
                "player_source" => s.player_source = v.parse().unwrap_or(0).min(1),
                "player_track" => s.player_track = v.parse().unwrap_or(-1),
                "pending_teardown" => {
                    s.pending_teardown = v
                        .split(',')
                        .filter_map(|x| x.trim().parse::<Ipv4Addr>().ok())
                        .collect();
                }
                _ => {}
            }
        }
        // 范围收敛，避免老配置 / 手改文件写出越界值。
        s.delay_preset = s.delay_preset.min(3);
        s.bitrate_kbps = if matches!(s.bitrate_kbps, 128 | 192 | 256) {
            s.bitrate_kbps
        } else {
            192
        };
        s.volume = s.volume.min(100);
        s.monitor_level = s.monitor_level.min(100);
        s.win_w = s.win_w.clamp(760.0, 2560.0);
        s.win_h = s.win_h.clamp(560.0, 1600.0);
        s.manual_offset = s.manual_offset.clamp(-200, 200);
        s
    }

    pub fn save(&self) {
        let p = path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let sel = self
            .selected
            .iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let rvol = self
            .receiver_vol
            .iter()
            .map(|(ip, v)| format!("{ip}:{v}"))
            .collect::<Vec<_>>()
            .join(",");
        let rdelay = self
            .receiver_delay
            .iter()
            .map(|(ip, ms)| format!("{ip}:{ms}"))
            .collect::<Vec<_>>()
            .join(",");
        let pending = self
            .pending_teardown
            .iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let body = format!(
            "volume={}\nstereo={}\nmonitor_on={}\nmonitor_level={}\ndelay_preset={}\nbitrate_kbps={}\nwin_w={}\nwin_h={}\nmanual_offset={}\nselected={}\nreceiver_vol={}\nreceiver_delay={}\nmusic_folder={}\nplayer_repeat={}\nplayer_source={}\nplayer_track={}\npending_teardown={}\n",
            self.volume,
            self.stereo as u8,
            self.monitor_on as u8,
            self.monitor_level,
            self.delay_preset,
            self.bitrate_kbps,
            self.win_w,
            self.win_h,
            self.manual_offset,
            sel,
            rvol,
            rdelay,
            self.music_folder,
            self.player_repeat,
            self.player_source,
            self.player_track,
            pending,
        );
        if let Err(e) = std::fs::write(p, body) {
            logw!("设置保存失败：{e}");
        }
    }
}
