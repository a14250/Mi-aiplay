//! 主界面：Apple Design 材料层级——分层表面、克制的字体层级、按压即反馈。
//! 明暗两套配色跟随系统自动切换；布局 = 标题 / 设备列表 / 播放控制 / 日志。
//!
//! Copyright (c) 2026 a14250。本文件为 cozyting Fork 修改模块，
//! 基于 JasirVoriya/cozyting (AGPL-3.0-only)，以 AGPL-3.0-only 授权。

use crate::cast::{self, Handle};
use crate::logs;
use crate::audio::{AudioSource, load_lyric_lines, PlayerState, ProbeShared, ProbeSide, RepeatMode};
use eframe::egui;
use egui::{Color32, RichText, Rounding, Sense, Stroke};
use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// 一套明暗主题下的材料色板（§12 Materials & depth）。
#[derive(Clone, Copy)]
struct Palette {
    bg: Color32,
    card: Color32,
    card_hi: Color32,
    line: Color32,
    text: Color32,
    dim: Color32,
    accent: Color32,
    ok: Color32,
    warn: Color32,
    err: Color32,
}

fn dark_palette() -> Palette {
    Palette {
        bg: Color32::from_rgb(0x1C, 0x1C, 0x1E),
        card: Color32::from_rgb(0x2C, 0x2C, 0x2E),
        card_hi: Color32::from_rgb(0x3A, 0x3A, 0x3C),
        line: Color32::from_rgb(0x48, 0x48, 0x4C),
        text: Color32::from_rgb(0xF2, 0xF2, 0xF7),
        dim: Color32::from_rgb(0x98, 0x98, 0x9F),
        accent: Color32::from_rgb(0x0A, 0x84, 0xFF),
        ok: Color32::from_rgb(0x30, 0xD1, 0x58),
        warn: Color32::from_rgb(0xFF, 0x9F, 0x0A),
        err: Color32::from_rgb(0xFF, 0x45, 0x3A),
    }
}

fn light_palette() -> Palette {
    Palette {
        bg: Color32::from_rgb(0xF2, 0xF2, 0xF7),
        card: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        card_hi: Color32::from_rgb(0xEB, 0xEB, 0xF0),
        line: Color32::from_rgb(0xD2, 0xD2, 0xD7),
        text: Color32::from_rgb(0x1C, 0x1C, 0x1E),
        dim: Color32::from_rgb(0x6E, 0x6E, 0x73),
        accent: Color32::from_rgb(0x00, 0x7A, 0xFF),
        ok: Color32::from_rgb(0x24, 0x8A, 0x3D),
        warn: Color32::from_rgb(0xFF, 0x95, 0x00),
        err: Color32::from_rgb(0xD7, 0x00, 0x15),
    }
}

/// 读取 Windows 系统主题：`AppsUseLightTheme` = 1 浅色，0 深色；读不到按深色兜底。
#[cfg(windows)]
fn detect_dark() -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    };
    let path = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
    let name = "AppsUseLightTheme";
    let wide_path: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let wide_name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut k = HKEY(std::ptr::null_mut());
        let open = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide_path.as_ptr()),
            0,
            KEY_READ,
            &mut k,
        );
        if open.0 != 0 {
            return true;
        }
        let mut val = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let query = RegQueryValueExW(
            k,
            PCWSTR(wide_name.as_ptr()),
            None,
            None,
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        );
        let _ = RegCloseKey(k);
        if query.0 != 0 {
            return true;
        }
        val == 0
    }
}

#[cfg(not(windows))]
fn detect_dark() -> bool {
    true
}

pub struct App {
    devices: BTreeMap<Ipv4Addr, (String, String)>, // ip -> (名称, 型号)
    selected: Vec<Ipv4Addr>,
    discovering: bool,
    discover_rx: Option<Receiver<Vec<(String, String, Ipv4Addr)>>>,
    handle: Option<Handle>,
    volume: u8,
    pending_volume: Option<u8>,
    stereo: bool,
    last_error: String,
    /// 本机同步出声
    monitor_on: bool,
    monitor_level: u8,
    /// 手动对齐微调 ms（正=本机延后，负=本机提前）。
    manual_offset: i32,
    /// 延迟档位下标（0=标准自动）
    delay_preset: usize,
    /// 编码码率 kbps
    bitrate_kbps: u32,
    /// 首次扫描尚未完成：首扫按记忆还原勾选，之后不再自动勾选新设备。
    first_scan: bool,
    /// App 级常驻延迟探针：共享参考 / 麦克风环，未投送也能测本机延迟。
    probe: Arc<ProbeShared>,
    /// 每台音箱独立音量（IP → 0..=100）；未记录时跟随全局 `volume`。
    receiver_vol: BTreeMap<Ipv4Addr, u8>,
    /// 每台音箱独立延迟微调（IP → ms，正=延后，负=提前，范围 −1000..1000）。
    receiver_delay: BTreeMap<Ipv4Addr, i32>,
    /// 本地音乐播放器共享状态（曲目列表 / 当前 / 进度 / 循环）。
    player: Arc<Mutex<PlayerState>>,
    /// 投送音频源：系统环回 / 本地音乐文件。
    source: AudioSource,
    /// 当前色板（随系统明暗）。
    pal: Palette,
    /// 上次记忆的窗口尺寸（用于变化后落盘）。
    saved_w: f32,
    saved_h: f32,
    /// 本次会话涉及、可能还挂着会话的音箱 IP（落盘成 `pending_teardown`，
    /// 崩溃后下次启动靠它补拆流）。
    pending_teardown: Vec<Ipv4Addr>,
}

/// 码率档位（对应 APK 编码规格弹层：128 / 192 / 256 kbps）。
const BITRATES: [(u32, &str); 3] = [(128, "128"), (192, "192"), (256, "256")];

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_fonts(&cc.egui_ctx);
        let dark = detect_dark();
        let pal = if dark { dark_palette() } else { light_palette() };
        let mut style = (*cc.egui_ctx.style()).clone();

        if dark {
            style.visuals = egui::Visuals::dark();
        } else {
            style.visuals = egui::Visuals::light();
        }
        style.visuals.dark_mode = dark;
        style.visuals.panel_fill = pal.bg;
        style.visuals.window_fill = pal.bg;
        style.visuals.window_stroke = Stroke::new(0.0_f32, Color32::TRANSPARENT);
        style.visuals.override_text_color = Some(pal.text);
        style.visuals.selection.bg_fill = pal.accent.gamma_multiply(0.30);

        let w = &mut style.visuals.widgets;
        w.noninteractive.bg_fill = pal.card;
        w.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.line);
        w.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal.dim);
        w.inactive.bg_fill = pal.card_hi;
        w.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text);
        w.hovered.bg_fill = pal.card_hi;
        w.hovered.fg_stroke = Stroke::new(1.0_f32, pal.text);
        w.active.bg_fill = pal.accent.gamma_multiply(0.22);
        w.active.fg_stroke = Stroke::new(1.0_f32, pal.accent);
        w.open.bg_fill = pal.card_hi;

        // §1 Response：足够大的可点区域；间距成组、对称。
        style.spacing.item_spacing = egui::vec2(12.0, 10.0);
        style.spacing.button_padding = egui::vec2(16.0, 9.0);
        style.spacing.menu_margin = egui::Margin::same(10.0);
        cc.egui_ctx.set_style(style);

        logs::logi!(
            "AirPlay for Windows 启动（AAC-LC 48k，WASAPI 回环采集，{}模式）",
            if dark { "深色" } else { "浅色" }
        );

        let saved = crate::settings::Settings::load();

        // App 级常驻探针：麦克风采集线程一直活着，共享参考 / 麦克风环，未投送也能测本机延迟。
        let probe = Arc::new(ProbeShared::new());
        let probe_stop = Arc::new(AtomicBool::new(false));
        #[cfg(windows)]
        {
            let p = probe.clone();
            let stop = probe_stop.clone();
            std::thread::Builder::new()
                .name("probe-mic".into())
                .spawn(move || crate::audio::probe::run_mic(p, stop))
                .expect("spawn probe mic thread");
        }
        #[cfg(not(windows))]
        {
            let _ = &probe_stop;
        }

        // 还原每台音箱独立音量。
        let mut receiver_vol: BTreeMap<Ipv4Addr, u8> = BTreeMap::new();
        for (ip, pct) in saved.receiver_vol.iter() {
            if let Ok(addr) = ip.parse::<Ipv4Addr>() {
                receiver_vol.insert(addr, *pct);
            }
        }
        // 还原每台音箱独立延迟微调。
        let mut receiver_delay: BTreeMap<Ipv4Addr, i32> = BTreeMap::new();
        for (ip, ms) in saved.receiver_delay.iter() {
            if let Ok(addr) = ip.parse::<Ipv4Addr>() {
                receiver_delay.insert(addr, (*ms).clamp(-1000, 1000));
            }
        }

        // 本地音乐播放器：还原文件夹 / 循环模式 / 源模式 / 上次曲目。
        let repeat = match saved.player_repeat {
            1 => RepeatMode::All,
            2 => RepeatMode::One,
            _ => RepeatMode::Off,
        };
        let source = if saved.player_source == 1 {
            AudioSource::File
        } else {
            AudioSource::Loopback
        };
        let mut player_state = PlayerState::new();
        player_state.folder = saved.music_folder.clone();
        player_state.repeat = repeat;
        if !player_state.folder.is_empty() {
            player_state.rescan();
            if saved.player_track >= 0 && (saved.player_track as usize) < player_state.tracks.len() {
                player_state.current = Some(saved.player_track as usize);
            }
            // 未投送时解码线程尚未启动，这里同步预读当前曲内嵌歌词，避免预览空白。
            if let Some(cur) = player_state.current {
                if let Some(t) = player_state.tracks.get(cur) {
                    player_state.lyrics = load_lyric_lines(&t.path);
                    crate::logs::logi!("内嵌歌词：{} 行", player_state.lyrics.len());
                }
            }
        }
        let player = Arc::new(Mutex::new(player_state));

        // 上次没干净收尾（崩溃 / 被强杀 / 建连失败）→ 启动就在后台给这些音箱补拆流。
        // 音箱侧挂着 mirroring 会话时，手机自带的 MiPlay 投送列表里是搜不到它的。
        let pending = saved.pending_teardown.clone();
        if !pending.is_empty() {
            crate::logs::logw!("检测到上次未收尾的音箱：{pending:?} → 启动补拆流");
            std::thread::Builder::new()
                .name("teardown-startup".into())
                .spawn(move || {
                    crate::cast::teardown(&pending);
                    // 清掉记录，避免每次启动都补一遍。
                    let mut s = crate::settings::Settings::load();
                    s.pending_teardown.clear();
                    s.save();
                })
                .ok();
        }

        Self {
            devices: BTreeMap::new(),
            selected: saved.selected,
            discovering: false,
            discover_rx: None,
            handle: None,
            volume: saved.volume,
            pending_volume: None,
            stereo: saved.stereo,
            last_error: String::new(),
            monitor_on: saved.monitor_on,
            monitor_level: saved.monitor_level,
            manual_offset: saved.manual_offset,
            delay_preset: saved.delay_preset,
            bitrate_kbps: saved.bitrate_kbps,
            first_scan: true,
            probe,
            receiver_vol,
            receiver_delay,
            player,
            source,
            pal,
            saved_w: saved.win_w,
            saved_h: saved.win_h,
            pending_teardown: Vec::new(),
        }
    }

    /// 把当前选择落盘（全局记忆）。
    fn persist(&self) {
        let p = self.player.lock().unwrap();
        let repeat = match p.repeat {
            RepeatMode::Off => 0,
            RepeatMode::All => 1,
            RepeatMode::One => 2,
        };
        let track = p.current.map(|i| i as i32).unwrap_or(-1);
        crate::settings::Settings {
            selected: self.selected.clone(),
            volume: self.volume,
            stereo: self.stereo,
            monitor_on: self.monitor_on,
            monitor_level: self.monitor_level,
            delay_preset: self.delay_preset,
            bitrate_kbps: self.bitrate_kbps,
            win_w: self.saved_w,
            win_h: self.saved_h,
            manual_offset: self.manual_offset,
            receiver_vol: self
                .receiver_vol
                .iter()
                .map(|(ip, v)| (ip.to_string(), *v))
                .collect(),
            receiver_delay: self
                .receiver_delay
                .iter()
                .map(|(ip, ms)| (ip.to_string(), *ms))
                .collect(),
            music_folder: p.folder.clone(),
            player_repeat: repeat,
            player_source: if self.source == AudioSource::File { 1 } else { 0 },
            player_track: track,
            pending_teardown: self.pending_teardown.clone(),
        }
        .save();
    }

    /// 窗口尺寸变化后落盘。
    fn persist_size(&mut self, w: f32, h: f32) {
        let w = w.clamp(760.0, 2560.0);
        let h = h.clamp(560.0, 1600.0);
        if (w - self.saved_w).abs() < 2.0 && (h - self.saved_h).abs() < 2.0 {
            return;
        }
        self.saved_w = w;
        self.saved_h = h;
        self.persist();
    }

    fn discover(&mut self, ctx: &egui::Context) {
        if self.discovering {
            return;
        }
        self.discovering = true;
        let (tx, rx) = channel();
        self.discover_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let list = cast::discover(Duration::from_millis(2500));
            let _ = tx.send(list);
            ctx.request_repaint();
        });
    }

    fn poll_discover(&mut self) {
        if let Some(rx) = &self.discover_rx {
            if let Ok(list) = rx.try_recv() {
                let count = list.len();
                let had_saved = !self.selected.is_empty();
                for (name, model, ip) in list {
                    self.devices.entry(ip).or_insert((name, model));
                    // 首启且没有记忆时，自动勾选扫到的全部设备；有记忆则按记忆还原，不自动勾新设备。
                    if self.first_scan && !had_saved && !self.selected.contains(&ip) {
                        self.selected.push(ip);
                    }
                }
                self.first_scan = false;
                logs::logi!("发现 {count} 台设备");
                self.discovering = false;
                self.discover_rx = None;
            }
        }
    }

    fn start(&mut self) {
        if self.selected.is_empty() || self.handle.is_some() {
            return;
        }
        let delay_ms = cast::DELAY_PRESETS[self.delay_preset].0;
        logs::logi!(
            "勾选设备：{:?} 本机出声={} 音量={} 延迟档={}",
            self.selected,
            self.monitor_on,
            self.volume,
            cast::DELAY_PRESETS[self.delay_preset].1
        );
        self.last_error.clear();
        // 先把目标写进待拆流记录：建连半途崩溃/被强杀时，下次启动才知道该拆哪台。
        self.pending_teardown = self.selected.clone();
        self.persist();
        self.handle = Some(cast::start(
            self.selected.clone(),
            self.volume,
            self.stereo,
            self.monitor_on,
            self.monitor_level,
            delay_ms,
            self.bitrate_kbps,
            self.manual_offset as i64,
            self.probe.clone(),
            self.source,
            self.player.clone(),
        ));
    }

    fn stop(&mut self) {
        // 停止必须**等到拆流走完**再放开：以前是 fire-and-forget，进程一退出
        // 协议 CLOSE 根本没发出去，音箱就留在 mirroring 态。
        if let Some(h) = &self.handle {
            let ok = h.stop_blocking(Duration::from_millis(1500));
            crate::logs::logi!("已请求停止投送（拆流{}）", if ok { "完成" } else { "超时，转后台补拆" });
        }
        self.finish_teardown();
        self.persist();
    }

    /// 句柄没了 / 拆流超时 / 建连失败时的兜底：按 IP 逐台补一次 TEARDOWN + CLOSE。
    ///
    /// 这是「投送结束后手机自带 MiPlay 搜不到音箱」的最后一层保险：不依赖会话句柄，
    /// 只需要 8899 控制通道的一次引导 + CLOSE，且不会打扰正在投送的其它音箱。
    fn finish_teardown(&mut self) {
        if self.pending_teardown.is_empty() {
            return;
        }
        let ips = std::mem::take(&mut self.pending_teardown);
        let r = crate::cast::teardown(&ips);
        if r.contains("fail=") && !r.split("fail=").nth(1).unwrap_or("").trim().is_empty() {
            // 有没确认的，留着记录让下次启动再补一次
            self.pending_teardown = r
                .split("fail=")
                .nth(1)
                .unwrap_or("")
                .split(',')
                .filter_map(|x| x.trim().split(':').next().unwrap_or("").parse::<Ipv4Addr>().ok())
                .collect();
            crate::logs::logw!("拆流未全部确认，保留待补：{:?}", self.pending_teardown);
        }
    }

    /// 点设备行实时启停：未投送时勾选并立即开播；投送中热加入 / 热退出一台。
    fn toggle_live(&mut self, ip: Ipv4Addr) {
        let casting = self.handle.is_some();
        if casting {
            // 建连阻塞阶段忽略热操作：此时 prewarm 尚未完成，误触热退出会打断会话、
            // 采集线程退出后被 core 报成 "source ended during prewarm"。
            let phase = self
                .handle
                .as_ref()
                .map(|h| h.snapshot().phase.clone())
                .unwrap_or_default();
            if phase == "连接中" {
                return;
            }
        }
        if !casting {
            if let Some(pos) = self.selected.iter().position(|x| *x == ip) {
                self.selected.remove(pos);
            } else {
                self.selected.push(ip);
            }
            self.persist();
            if self.selected.is_empty() {
                return;
            }
            self.start();
            return;
        }
        if let Some(h) = &self.handle {
            if self.selected.contains(&ip) {
                h.remove_receiver(ip);
                self.selected.retain(|x| *x != ip);
                self.persist();
                if self.selected.is_empty() {
                    self.stop();
                }
            } else {
                h.add_receiver(ip);
                self.selected.push(ip);
                self.persist();
            }
        }
    }

    /// 顶部本地音乐播放器：源切换、封面/曲目、播放控制、进度与曲目列表。
    fn draw_player(&mut self, ui: &mut egui::Ui, pal: Palette) {
        let (tracks, current, playing, repeat, position_ms, total_ms, folder, lyrics) = {
            let p = self.player.lock().unwrap();
            (
                p.tracks.clone(),
                p.current,
                p.playing,
                p.repeat,
                p.position_ms,
                p.total_ms,
                p.folder.clone(),
                p.lyrics.clone(),
            )
        };
        let player = self.player.clone();

        card(ui, pal, |ui| {
            // 行1：音频源分段（左）+ 选择文件夹（右）。
            ui.horizontal(|ui| {
                ui.label(RichText::new("音频源").size(12.0).color(pal.dim));
                ui.add_space(4.0);
                let seg = |ui: &mut egui::Ui, label: &str, active: bool| -> bool {
                    let fill = if active {
                        pal.accent.gamma_multiply(0.18)
                    } else {
                        pal.card_hi
                    };
                    let resp = ui
                        .add(
                            egui::Button::new(RichText::new(label).size(12.0).color(if active { pal.accent } else { pal.text }))
                                .rounding(Rounding::same(10.0))
                                .fill(fill),
                        )
                        .on_hover_text(if active { "当前音频源" } else { "切换到该音频源" });
                    resp.clicked()
                };
                let mut next = self.source;
                if seg(ui, "系统声音", self.source == AudioSource::Loopback) {
                    next = AudioSource::Loopback;
                }
                if seg(ui, "本地音乐", self.source == AudioSource::File) {
                    next = AudioSource::File;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let folder_btn = ui
                        .add(
                            egui::Button::new(RichText::new("选择文件夹").size(12.0).color(pal.text))
                                .rounding(Rounding::same(10.0))
                                .fill(pal.card_hi),
                        )
                        .on_hover_text("扫描本地音乐文件夹");
                    if folder_btn.clicked() {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            let dir = dir.to_string_lossy().to_string();
                            let mut p = player.lock().unwrap();
                            p.folder = dir;
                            p.rescan();
                            drop(p);
                            self.persist();
                        }
                    }
                });

                if next != self.source {
                    self.source = next;
                    if self.handle.is_some() {
                        self.stop();
                    }
                    self.persist();
                }
            });

            ui.add_space(10.0);

            ui.horizontal(|ui| {
                // 封面固定 46×46，不被标题拉伸。
                let cover = egui::Frame::none()
                    .fill(pal.accent.gamma_multiply(0.16))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::same(0.0));
                cover.show(ui, |ui| {
                    ui.set_min_size(egui::vec2(46.0, 46.0));
                    ui.set_max_width(46.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("♪").size(22.0).color(pal.accent));
                    });
                });
                ui.add_space(10.0);

                // 标题列：限制最大宽度、单行截断，避免超长歌名撑爆整行。
                let title = current
                    .and_then(|i| tracks.get(i))
                    .map(|t| t.title.clone())
                    .unwrap_or_else(|| if tracks.is_empty() { "未选择音乐文件夹".into() } else { "选择曲目开始播放".into() });
                let sub = if tracks.is_empty() {
                    folder.clone()
                } else {
                    format!("共 {} 首", tracks.len())
                };
                ui.vertical(|ui| {
                    ui.set_max_width((ui.available_width() * 0.5).max(140.0));
                    ui.add(
                        egui::Label::new(RichText::new(title).size(14.0).strong().color(pal.text))
                            .truncate(),
                    );
                    ui.add(
                        egui::Label::new(RichText::new(sub).size(11.5).color(pal.dim))
                            .truncate(),
                    );
                });

                // 控制组右对齐（RTL 下逆序添加，保证左→右：循环/上一首/播放/下一首）。
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // 下一首
                    if ui
                        .add(
                            egui::Button::new(RichText::new("⏭").size(15.0).color(pal.text))
                                .rounding(Rounding::same(10.0))
                                .fill(pal.card_hi),
                        )
                        .clicked()
                    {
                        player.lock().unwrap().next();
                    }

                    // 播放 / 暂停
                    let play_label = if playing { "⏸" } else { "▶" };
                    let play_btn = ui
                        .add(
                            egui::Button::new(RichText::new(play_label).size(17.0).color(Color32::WHITE))
                                .rounding(Rounding::same(16.0))
                                .min_size(egui::vec2(44.0, 44.0))
                                .fill(pal.accent),
                        )
                        .on_hover_text(if playing { "暂停" } else { "播放" });
                    if play_btn.clicked() {
                        player.lock().unwrap().toggle_play();
                    }

                    // 上一首
                    if ui
                        .add(
                            egui::Button::new(RichText::new("⏮").size(15.0).color(pal.text))
                                .rounding(Rounding::same(10.0))
                                .fill(pal.card_hi),
                        )
                        .clicked()
                    {
                        player.lock().unwrap().prev();
                    }

                    // 循环
                    let cycle_label = match repeat {
                        RepeatMode::Off => "循环:关",
                        RepeatMode::All => "循环:列表",
                        RepeatMode::One => "循环:单曲",
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(cycle_label).size(11.5).color(pal.dim))
                                .rounding(Rounding::same(10.0))
                                .fill(pal.card_hi),
                        )
                        .clicked()
                    {
                        let mut p = player.lock().unwrap();
                        p.repeat = match p.repeat {
                            RepeatMode::Off => RepeatMode::All,
                            RepeatMode::All => RepeatMode::One,
                            RepeatMode::One => RepeatMode::Off,
                        };
                        drop(p);
                        self.persist();
                    }
                });
            });

            // 进度条：可点击 / 拖动跳转，按当前解码位置估算。
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(fmt_ms(position_ms)).size(11.5).color(pal.dim));
                ui.add_space(6.0);
                let progress = if total_ms > 0 {
                    (position_ms.min(total_ms) as f32 / total_ms as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                // 预留右端时间标签宽度，避免进度条占满后把右侧时间挤出右缘。
                let right_label_w = 56.0;
                let track_w = (ui.available_width() - right_label_w - 12.0).max(40.0);
                let resp =
                    ui.allocate_response(egui::vec2(track_w, 16.0), Sense::click_and_drag());
                let rect = resp.rect;

                // 点击 / 拖动：按比例换算目标位置，写回 seek_ms 并即时刷新预览。
                if (resp.dragged() || resp.clicked()) && total_ms > 0 {
                    if let Some(pos) = resp.interact_pointer_pos() {
                        let f = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
                        let target = (f * total_ms as f32) as u64;
                        let mut p = player.lock().unwrap();
                        p.seek_ms = Some(target);
                        p.position_ms = target;
                    }
                }

                let painter = ui.painter_at(rect);
                let cy = rect.center().y;
                let h = 4.0;
                let round = Rounding::same(2.0);
                let track_rect = egui::Rect::from_min_max(
                    egui::pos2(rect.left(), cy - h / 2.0),
                    egui::pos2(rect.right(), cy + h / 2.0),
                );
                painter.rect(track_rect, round, pal.card_hi, Stroke::NONE);
                let fill_w = progress * rect.width();
                if fill_w > 0.0 {
                    let fill_rect = egui::Rect::from_min_max(
                        egui::pos2(rect.left(), cy - h / 2.0),
                        egui::pos2(rect.left() + fill_w, cy + h / 2.0),
                    );
                    painter.rect(fill_rect, round, pal.accent, Stroke::NONE);
                }
                let knob_x = (rect.left() + fill_w).clamp(rect.left(), rect.right());
                painter.circle_filled(egui::pos2(knob_x, cy), 6.0, pal.accent);

                ui.add_space(6.0);
                ui.label(RichText::new(fmt_ms(total_ms)).size(11.5).color(pal.dim));
            });

            // 内嵌歌词：随播放进度高亮当前行并居中跟随；无时间戳时静态展示。
            if !lyrics.is_empty() {
                let timed = lyrics.iter().any(|l| l.time_ms > 0);
                let cur_idx = if timed {
                    let mut idx = 0usize;
                    for (i, l) in lyrics.iter().enumerate() {
                        if l.time_ms <= position_ms {
                            idx = i;
                        } else {
                            break;
                        }
                    }
                    Some(idx)
                } else {
                    None
                };
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .max_height(120.0)
                    .show(ui, |ui| {
                        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                            for (i, line) in lyrics.iter().enumerate() {
                                let is_cur = cur_idx == Some(i);
                                let text_color = if is_cur { pal.accent } else { pal.dim };
                                let lyric_text = RichText::new(&line.text)
                                    .size(if is_cur { 14.0 } else { 12.5 })
                                    .color(text_color);
                                let lyric_text = if is_cur { lyric_text.strong() } else { lyric_text };
                                let resp = ui
                                    .add(egui::Label::new(lyric_text).truncate())
                                    .on_hover_text(&line.text);
                                if is_cur {
                                    resp.scroll_to_me(Some(egui::Align::Center));
                                }
                            }
                        });
                    });
            } else if !tracks.is_empty() {
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                    ui.label(RichText::new("暂无歌词（文件未内嵌歌词，且同目录无同名 .lrc）").size(12.5).color(pal.dim));
                });
            }
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_discover();
        // 首次进入自动扫一次设备。
        if self.devices.is_empty() && !self.discovering && self.discover_rx.is_none() {
            self.discover(ctx);
        }
        ctx.request_repaint_after(Duration::from_millis(200));

        // 投送结束（失败/停止）后回收句柄，失败原因留在界面上
        let finished = self
            .handle
            .as_ref()
            .map(|h| {
                let p = h.snapshot().phase;
                p == "已停止" || p == "失败"
            })
            .unwrap_or(false);
        if finished {
            if let Some(h) = self.handle.take() {
                let snap = h.snapshot();
                if snap.phase == "失败" {
                    self.last_error = snap.error.clone();
                }
                crate::logs::logi!("投送结束，补一次拆流收尾");
                self.finish_teardown();
                self.persist();
            }
        }

        let snapshot = self.handle.as_ref().map(|h| h.snapshot());
        let audio = self.handle.as_ref().map(|h| h.audio_snapshot());
        let casting = snapshot
            .as_ref()
            .map(|s| s.phase != "已停止" && s.phase != "失败")
            .unwrap_or(false);

        // 记忆上次窗口大小：尺寸变化后落盘。
        let screen = ctx.input(|i| i.screen_rect());
        self.persist_size(screen.width(), screen.height());

        let pal = self.pal;
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(pal.bg).inner_margin(egui::Margin::same(22.0)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .stick_to_bottom(false)
                    .show(ui, |ui| {
                        // 标题：大标题收紧字距，副标题次级灰（§15 Typography）
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("AirPlay")
                                    .size(26.0)
                                    .strong()
                                    .color(pal.text),
                            );
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Windows 投送端 · 系统声音 → 音箱")
                                    .size(13.0)
                                    .color(pal.dim),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let (label, color) = match snapshot.as_ref() {
                                    Some(s) if s.phase == "投送中" => ("投送中", pal.ok),
                                    Some(s) if s.phase == "连接中" => ("连接中", pal.warn),
                                    Some(s) if s.phase == "失败" => ("失败", pal.err),
                                    Some(s) if s.phase == "重连中" => ("重连中", pal.warn),
                                    Some(_) => ("已停止", pal.dim),
                                    None => ("未投送", pal.dim),
                                };
                                pill(ui, label, color);
                            });
                        });

                        self.draw_player(ui, pal);

                        ui.add_space(16.0);

                // 设备卡
                card(ui, pal, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("输出设备").size(13.0).color(pal.dim));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            // 主投送 / 停止按钮置于设备卡顶部（原手动 IP 位置）。
                            if casting {
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new("停止投送").size(13.0))
                                            .fill(pal.card_hi)
                                            .rounding(Rounding::same(12.0)),
                                    )
                                    .clicked()
                                {
                                    self.stop();
                                }
                            } else if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("开始投送").size(13.0).color(Color32::WHITE),
                                    )
                                    .fill(pal.accent)
                                    .rounding(Rounding::same(12.0))
                                    .min_size(egui::vec2(100.0, 34.0)),
                                )
                                .clicked()
                            {
                                self.start();
                            }
                            if ui
                                .add_enabled(
                                    !self.discovering,
                                    egui::Button::new(RichText::new(
                                        if self.discovering { "扫描中…" } else { "重新扫描" },
                                    ).size(12.5)),
                                )
                                .clicked()
                            {
                                self.discover(ctx);
                            }
                            ui.label(
                                RichText::new(format!("{} 台", self.devices.len()))
                                    .size(12.0)
                                    .color(pal.dim),
                            );
                        });
                    });
                    ui.add_space(8.0);

                    // 本机同步出声行（对应 APK「本机播放」）：勾选即一起出声，热切换不断流。
                    let mon_active = snapshot.as_ref().map(|s| s.monitor_active).unwrap_or(false);
                    let mon_measured = snapshot.as_ref().map(|s| s.monitor_measured_ms).unwrap_or(-1);
                    let mon_target = snapshot.as_ref().map(|s| s.monitor_target_ms).unwrap_or(-1);
                    let mon_excl = snapshot.as_ref().map(|s| s.monitor_exclusive).unwrap_or(false);
                    let mon_fill = if self.monitor_on {
                        pal.accent.gamma_multiply(0.14)
                    } else {
                        pal.card_hi.gamma_multiply(0.55)
                    };
                    let mon_stroke = if self.monitor_on {
                        Stroke::new(1.0_f32, pal.accent.gamma_multiply(0.55))
                    } else {
                        Stroke::new(1.0_f32, pal.line)
                    };
                    egui::Frame::none()
                        .fill(mon_fill)
                        .rounding(Rounding::same(12.0))
                        .stroke(mon_stroke)
                        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let mut is_on = self.monitor_on;
                                if ui.checkbox(&mut is_on, "").changed() {
                                    self.monitor_on = is_on;
                                    if let Some(h) = &self.handle {
                                        h.set_monitor(is_on);
                                    }
                                    self.persist();
                                }
                                ui.vertical(|ui| {
                                    ui.label(RichText::new("本机播放 · PC 扬声器").size(14.0));
                                    let sub = if mon_active {
                                        let mode = if mon_excl { "独占" } else { "共享" };
                                        if mon_measured >= 0 && mon_target > 0 {
                                            format!("同步出声中 · {mode} · 实测 {mon_measured}ms / 目标 {mon_target}ms")
                                        } else {
                                            format!("同步出声中 · {mode}")
                                        }
                                    } else {
                                        "本机扬声器，与音箱同时出声".into()
                                    };
                                    ui.label(RichText::new(sub).size(11.5).color(pal.dim));
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let mut v = self.monitor_level as i32;
                                        if ui
                                            .add_sized(
                                                [150.0, 18.0],
                                                egui::Slider::new(&mut v, 0..=100).show_value(false),
                                            )
                                            .changed()
                                        {
                                            self.monitor_level = v as u8;
                                            if let Some(h) = &self.handle {
                                                h.set_monitor_level(v as u8);
                                            }
                                            self.persist();
                                        }
                                        ui.label(RichText::new(format!("{}%", self.monitor_level)).size(12.5));
                                    },
                                );
                            });
                            // 手动对齐微调：− 本机提前、+ 本机延后，步长 10ms，落盘记忆。
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("对齐微调").size(11.5).color(pal.dim));
                                let step = 10i32;
                                let minus = egui::Button::new("−").rounding(Rounding::same(8.0)).fill(pal.card_hi);
                                let plus = egui::Button::new("+").rounding(Rounding::same(8.0)).fill(pal.card_hi);
                                if ui.add(minus).clicked() {
                                    self.manual_offset = (self.manual_offset - step).clamp(-200, 200);
                                    if let Some(h) = &self.handle {
                                        h.set_manual_offset(self.manual_offset as i64);
                                    }
                                    self.persist();
                                }
                                let label = if self.manual_offset > 0 {
                                    format!("+{}ms", self.manual_offset)
                                } else if self.manual_offset < 0 {
                                    format!("−{}ms", -self.manual_offset)
                                } else {
                                    "0ms".into()
                                };
                                ui.label(RichText::new(label).size(12.5).color(pal.text));
                                if ui.add(plus).clicked() {
                                    self.manual_offset = (self.manual_offset + step).clamp(-200, 200);
                                    if let Some(h) = &self.handle {
                                        h.set_manual_offset(self.manual_offset as i64);
                                    }
                                    self.persist();
                                }
                                ui.label(RichText::new("本机偏快则 −，偏慢则 +").size(11.0).color(pal.dim));
                            });
                        });
                    ui.add_space(8.0);

                    if self.devices.is_empty() {
                        ui.label(
                            RichText::new("还没有设备。确认电脑和音箱在同一个 Wi-Fi，点「重新扫描」。")
                                .size(12.5)
                                .color(pal.dim),
                        );
                    }

                    let rows: Vec<(Ipv4Addr, String, String)> = self
                        .devices
                        .iter()
                        .map(|(ip, (n, m))| (*ip, n.clone(), m.clone()))
                        .collect();
                    for (ip, name, model) in rows {
                        let checked = self.selected.contains(&ip);
                        let stat = snapshot
                            .as_ref()
                            .and_then(|s| s.receivers.iter().find(|r| r.ip == ip.to_string()))
                            .cloned();
                        // 整行点击只绑定标题行（勾选/名称/状态）；控件行由各自按钮、滑杆独立拾取，
                        // 避免整行大交互热区吞掉延迟 −/+ 按钮的点击。
                        let mut head_rect = egui::Rect::NOTHING;

                        let base_fill = if checked {
                            pal.accent.gamma_multiply(0.14)
                        } else {
                            pal.card_hi.gamma_multiply(0.55)
                        };
                        let stroke = if checked {
                            Stroke::new(1.0_f32, pal.accent.gamma_multiply(0.55))
                        } else {
                            Stroke::new(1.0_f32, pal.line)
                        };
                        egui::Frame::none()
                            .fill(base_fill)
                            .rounding(Rounding::same(12.0))
                            .stroke(stroke)
                            .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    head_rect = ui.horizontal(|ui| {
                                        // 勾选标记仅作视觉：标题行点击即实时启停，不走独立 checkbox。
                                        let (_id, mark_rect) = ui.allocate_space(egui::vec2(20.0, 20.0));
                                        let painter = ui.painter_at(mark_rect);
                                        let mr = egui::Rounding::same(6.0);
                                        if checked {
                                            painter.rect(mark_rect, mr, pal.accent, Stroke::new(1.0_f32, pal.accent));
                                            let mid = egui::pos2(mark_rect.left() + 5.0_f32, mark_rect.center().y);
                                            let down = egui::pos2(mark_rect.left() + 8.0_f32, mark_rect.bottom() - 5.0_f32);
                                            let up = egui::pos2(mark_rect.right() - 5.0_f32, mark_rect.top() + 6.0_f32);
                                            painter.line_segment([mid, down], Stroke::new(2.0_f32, Color32::WHITE));
                                            painter.line_segment([down, up], Stroke::new(2.0_f32, Color32::WHITE));
                                        } else {
                                            painter.rect(mark_rect, mr, Color32::TRANSPARENT, Stroke::new(1.0_f32, pal.line));
                                        }
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new(&name)
                                                    .size(14.0)
                                                    .color(pal.text),
                                            );
                                            let sub = if model.is_empty() {
                                                ip.to_string()
                                            } else {
                                                format!("{} · {}", ip, model)
                                            };
                                            ui.label(RichText::new(sub).size(11.5).color(pal.dim));
                                        });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if let Some(st) = &stat {
                                                    let lat = st
                                                        .latency_ms
                                                        .map(|v| format!("{v} ms"))
                                                        .unwrap_or_else(|| "— ms".into());
                                                    ui.label(RichText::new(lat).size(11.5).color(pal.dim));
                                                    let (txt, c) = if st.error.is_some() {
                                                        ("异常", pal.err)
                                                    } else if st.phase.contains("播放") {
                                                        ("投送中", pal.ok)
                                                    } else {
                                                        (st.phase.as_str(), pal.warn)
                                                    };
                                                    ui.label(RichText::new(txt).size(11.5).color(c));
                                                }
                                            },
                                        );
                                    }).response.rect;
                                    // 每台设备独立控制：音量滑杆 + 延迟微调（仅勾选显示）。
                                    if checked {
                                        // 独立音量：拖动即时热下发，未记录时跟随全局音箱音量。
                                        let rv = self.receiver_vol.get(&ip).copied().unwrap_or(self.volume);
                                        let mut v = rv as i32;
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new("音量").size(11.5).color(pal.dim));
                                            let slider_resp = ui
                                                .add_sized(
                                                    [150.0, 18.0],
                                                    egui::Slider::new(&mut v, 0..=100).show_value(false),
                                                );
                                            if slider_resp.changed() {
                                                let p = v as u8;
                                                self.receiver_vol.insert(ip, p);
                                                if let Some(h) = &self.handle {
                                                    h.set_receiver_volume(ip, p);
                                                }
                                                self.persist();
                                            }
                                            ui.label(RichText::new(format!("{}%", v)).size(12.0).color(pal.text));
                                        });
                                        // 独立延迟微调：步长 10ms，范围 −1000..1000；正值=该台延后，负值=提前。
                                        let mut d = self.receiver_delay.get(&ip).copied().unwrap_or(0);
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new("延迟").size(11.5).color(pal.dim));
                                            let minus = egui::Button::new("−").rounding(Rounding::same(8.0)).fill(pal.card_hi);
                                            let plus = egui::Button::new("+").rounding(Rounding::same(8.0)).fill(pal.card_hi);
                                            let minus_resp = ui.add(minus);
                                            if minus_resp.clicked() {
                                                d = (d - 10).clamp(-1000, 1000);
                                                self.receiver_delay.insert(ip, d);
                                                if let Some(h) = &self.handle {
                                                    h.set_receiver_delay(ip, d);
                                                }
                                                self.persist();
                                            }
                                            let dl = if d > 0 {
                                                format!("+{}ms", d)
                                            } else if d < 0 {
                                                format!("−{}ms", -d)
                                            } else {
                                                "0ms".into()
                                            };
                                            ui.label(RichText::new(dl).size(12.0).color(pal.text));
                                            let plus_resp = ui.add(plus);
                                            if plus_resp.clicked() {
                                                d = (d + 10).clamp(-1000, 1000);
                                                self.receiver_delay.insert(ip, d);
                                                if let Some(h) = &self.handle {
                                                    h.set_receiver_delay(ip, d);
                                                }
                                                self.persist();
                                            }
                                            ui.label(RichText::new("慢则 +，快则 −").size(11.0).color(pal.dim));
                                        });
                                    }
                                });
                            });
                        let resp = ui.interact(
                            head_rect,
                            egui::Id::new(("dev", ip.to_string())),
                            egui::Sense::click(),
                        );
                        if resp.clicked() {
                            self.toggle_live(ip);
                        }
                        ui.add_space(8.0);
                    }
                });

                ui.add_space(14.0);

                // 控制卡
                card(ui, pal, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new("音箱音量").size(11.5).color(pal.dim));
                            ui.horizontal(|ui| {
                                let mut v = self.volume as i32;
                                if ui
                                    .add_sized(
                                        [220.0, 18.0],
                                        egui::Slider::new(&mut v, 0..=100).show_value(false),
                                    )
                                    .changed()
                                {
                                    self.volume = v as u8;
                                    // 全局总控覆盖单台：把所有已记录的独立音量同步到新全局值。
                                    for p in self.receiver_vol.values_mut() {
                                        *p = self.volume;
                                    }
                                    self.pending_volume = Some(v as u8);
                                    self.persist();
                                }
                                ui.label(RichText::new(format!("{}%", self.volume)).size(13.0).color(pal.text));
                            });
                        });

                        ui.add_space(24.0);
                        ui.vertical(|ui| {
                            ui.label(RichText::new("立体声组").size(11.5).color(pal.dim));
                            ui.add_enabled_ui(!casting, |ui| {
                                let mut st = self.stereo;
                                if ui
                                    .checkbox(&mut st, RichText::new("前两台分左右").size(12.5))
                                    .changed()
                                {
                                    self.stereo = st;
                                    self.persist();
                                }
                            });
                        });
                    });

                    // 延迟档位：标准（自动）/ 均衡 400 / 低延迟 250 / 极速 150。
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("延迟档位").size(11.5).color(pal.dim));
                        ui.add_enabled_ui(!casting, |ui| {
                            for (idx, (ms, name)) in cast::DELAY_PRESETS.iter().enumerate() {
                                let active = self.delay_preset == idx;
                                let label = if *ms == 0 {
                                    format!("{name}·自动")
                                } else {
                                    format!("{name}·{ms}ms")
                                };
                                let btn = egui::Button::new(RichText::new(label).size(12.0))
                                    .rounding(Rounding::same(10.0));
                                let btn = if active {
                                    btn.fill(pal.accent.gamma_multiply(0.30))
                                } else {
                                    btn.fill(pal.card_hi)
                                };
                                if ui.add(btn).clicked() {
                                    self.delay_preset = idx;
                                    self.persist();
                                }
                                ui.add_space(6.0);
                            }
                        });
                    });

                    // 码率档位：128 / 192 / 256 kbps（对应 APK 编码规格弹层）。
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("码率档位").size(11.5).color(pal.dim));
                        ui.add_enabled_ui(!casting, |ui| {
                            for (kbps, label) in BITRATES.iter() {
                                let active = self.bitrate_kbps == *kbps;
                                let btn = egui::Button::new(RichText::new(format!("{label} kbps")).size(12.0))
                                    .rounding(Rounding::same(10.0));
                                let btn = if active {
                                    btn.fill(pal.accent.gamma_multiply(0.30))
                                } else {
                                    btn.fill(pal.card_hi)
                                };
                                if ui.add(btn).clicked() {
                                    self.bitrate_kbps = *kbps;
                                    self.persist();
                                }
                                ui.add_space(6.0);
                            }
                        });
                    });

                    // 分段延迟实测：分别测本机扬声器 / 音箱两路端到端延迟，按差值对齐。
                    let loc_ms = snapshot.as_ref().map(|s| s.probe_local_ms).unwrap_or(-1);
                    let loc_state = snapshot
                        .as_ref()
                        .map(|s| s.probe_local_state.clone())
                        .unwrap_or_default();
                    let spk_ms = snapshot.as_ref().map(|s| s.probe_speaker_ms).unwrap_or(-1);
                    let spk_state = snapshot
                        .as_ref()
                        .map(|s| s.probe_speaker_state.clone())
                        .unwrap_or_default();
                    let measuring = loc_state == "测量中" || spk_state == "测量中";

                    let readout = |state: &str, ms: i64, empty: &str, ok_tail: &str| -> (String, egui::Color32) {
                        match state {
                            "测量中" => ("测量中…".into(), pal.warn),
                            "已测" => (format!("实测 {ms}ms{ok_tail}"), pal.ok),
                            "不可靠" => ("不可靠：调高音量、保持安静环境".into(), pal.err),
                            _ => (empty.into(), pal.dim),
                        }
                    };

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("本机延迟").size(11.5).color(pal.dim));
                        ui.add_enabled_ui(!measuring, |ui| {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("测本机").size(12.0))
                                        .rounding(Rounding::same(10.0))
                                        .fill(pal.card_hi),
                                )
                                .clicked()
                            {
                                // 互相关测量含窗口等待 + FFT，放后台线程，避免阻塞 UI。
                                let p = self.probe.clone();
                                std::thread::spawn(move || p.measure(ProbeSide::Local));
                            }
                        });
                        let (text, color) = readout(
                            &loc_state,
                            loc_ms,
                            "测本机：保留本机出声、音箱尽量安静",
                            "",
                        );
                        ui.label(RichText::new(text).size(12.0).color(color));
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("音箱延迟").size(11.5).color(pal.dim));
                        ui.add_enabled_ui(casting && !measuring, |ui| {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("测音箱").size(12.0))
                                        .rounding(Rounding::same(10.0))
                                        .fill(pal.card_hi),
                                )
                                .clicked()
                            {
                                let p = self.probe.clone();
                                std::thread::spawn(move || p.measure(ProbeSide::Speaker));
                            }
                        });
                        let (text, color) = readout(
                            &spk_state,
                            spk_ms,
                            "测音箱：只留音箱出声，本机可静音",
                            " · 已用于对齐",
                        );
                        ui.label(RichText::new(text).size(12.0).color(color));
                    });
                    if loc_ms >= 0 && spk_ms >= 0 {
                        let diff = spk_ms - loc_ms;
                        let rel = if diff >= 0 {
                            format!("音箱比本机慢 {diff}ms，本机已对齐到音箱时刻")
                        } else {
                            format!("本机比音箱慢 {}ms，注意本机缓冲已偏大", -diff)
                        };
                        ui.add_space(4.0);
                        ui.label(RichText::new(rel).size(11.5).color(pal.dim));
                    }

                    if let Some(p) = self.pending_volume.take() {
                        if let Some(h) = &self.handle {
                            h.set_volume(p);
                        }
                    }

                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(8.0);

                    let kbps = audio.as_ref().map(|a| a.kbps).unwrap_or(0.0);
                    let frames = audio.as_ref().map(|a| a.frames).unwrap_or(0);
                    let fmt = audio
                        .as_ref()
                        .filter(|a| a.sample_rate > 0)
                        .map(|a| format!("{}Hz {}ch {}bit", a.sample_rate, a.channels, a.bits))
                        .unwrap_or_else(|| "—".into());
                    let delay = snapshot.as_ref().map(|s| s.delay_ms).unwrap_or(0);
                    let elapsed = snapshot.as_ref().map(|s| s.elapsed_s).unwrap_or(0);
                    let configured = snapshot
                        .as_ref()
                        .map(|s| s.bitrate_kbps)
                        .filter(|b| *b > 0)
                        .unwrap_or(self.bitrate_kbps);

                    ui.horizontal_wrapped(|ui| {
                        metric(ui, pal, "编码", &format!("AAC-LC 48k · {configured} kbps"));
                        metric(ui, pal, "实测码率", &format!("{kbps:.0} kbps"));
                        metric(ui, pal, "采集", &fmt);
                        metric(ui, pal, "目标延迟", &format!("{delay} ms"));
                        metric(ui, pal, "已投送", &format!("{frames} 帧 / {elapsed}s"));
                    });

                    if !self.last_error.is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("上次失败：{}", self.last_error))
                                .size(12.0)
                                .color(pal.err),
                        );
                    }
                    if let Some(s) = &snapshot {
                        if !s.error.is_empty() {
                            ui.add_space(6.0);
                            ui.label(RichText::new(format!("错误：{}", s.error)).size(12.0).color(pal.err));
                        }
                    }
                });

                ui.add_space(14.0);

                // 日志
                card(ui, pal, |ui| {
                    egui::CollapsingHeader::new(RichText::new("日志").size(13.0))
                        .default_open(false)
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, true])
                                .max_height(220.0)
                                .stick_to_bottom(true)
                                .show(ui, |ui| {
                                    let lines: Vec<String> = logs::ring()
                                        .lock()
                                        .map(|r| r.iter().cloned().collect())
                                        .unwrap_or_default();
                                    for l in lines {
                                        ui.label(
                                            RichText::new(l)
                                                .monospace()
                                                .size(11.0)
                                                .color(pal.dim),
                                        );
                                    }
                                });
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!("日志文件：{}", logs::log_path().display()))
                                    .size(10.5)
                                    .color(pal.dim),
                            );
                            if ui.small_button("复制日志路径").clicked() {
                                ui.output_mut(|o| {
                                    o.copied_text = logs::log_path().display().to_string()
                                });
                            }
                        });
                });
            });
        });
    }
}

fn fmt_ms(ms: u64) -> String {
    let total = (ms / 1000) as u32;
    let m = total / 60;
    let s = total % 60;
    format!("{:02}:{:02}", m, s)
}

fn pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(color.gamma_multiply(0.16))
        .rounding(Rounding::same(18.0))
        .inner_margin(egui::Margin::symmetric(12.0, 5.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.5).color(color));
        });
}

fn metric(ui: &mut egui::Ui, pal: Palette, key: &str, value: &str) {
    ui.vertical(|ui| {
        ui.label(RichText::new(key).size(11.0).color(pal.dim));
        ui.label(RichText::new(value).size(13.0).color(pal.text));
    });
    ui.add_space(20.0);
}

fn card(ui: &mut egui::Ui, pal: Palette, body: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(pal.card)
        .rounding(Rounding::same(16.0))
        .stroke(Stroke::new(1.0_f32, pal.line))
        .inner_margin(egui::Margin::same(16.0))
        .show(ui, body);
}

fn install_fonts(ctx: &egui::Context) {
    // §15 系统字体优先：拉丁沿用内置无衬线，CJK 作为回退挂在族尾，不抢西文字形。
    let candidates = [
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\msyhl.ttc",
        "C:\\Windows\\Fonts\\simhei.ttf",
        "C:\\Windows\\Fonts\\simsun.ttc",
    ];
    let mut fonts = egui::FontDefinitions::default();
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let data = egui::FontData::from_owned(bytes);
            fonts.font_data.insert("cjk".to_owned(), data);
            if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                list.push("cjk".to_owned());
            }
            if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
                list.push("cjk".to_owned());
            }
            logs::logi!("中文字体：{path}");
            break;
        }
    }
    ctx.set_fonts(fonts);
}

impl Drop for App {
    /// 关窗 / Alt+F4 / 正常退出：进程真正结束前，先把投送会话拆干净。
    ///
    /// 这里是「投送结束后手机自带 MiPlay 搜不到音箱」在桌面端的最后一道保险——
    /// eframe 退出流程不会等投送线程，必须自己阻塞等拆流，再按 IP 补一次 CLOSE。
    fn drop(&mut self) {
        if let Some(h) = self.handle.take() {
            let ok = h.stop_blocking(Duration::from_millis(1500));
            crate::logs::logi!("退出：停止投送（拆流{}）", if ok { "完成" } else { "超时，转补拆" });
        }
        self.finish_teardown();
        let mut s = crate::settings::Settings::load();
        s.pending_teardown = self.pending_teardown.clone();
        s.save();
        crate::logs::logi!("退出：拆流收尾完成，遗留记录 {:?}", self.pending_teardown);
    }
}
