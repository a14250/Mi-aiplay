//! 主界面：克制的中性深色，不套任何品牌皮肤。
//! 布局 = 标题 / 设备列表 / 播放控制 / 日志。

use crate::cast::{self, Handle};
use crate::logs;
use eframe::egui;
use egui::{Color32, RichText, Rounding, Stroke};
use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

const BG: Color32 = Color32::from_rgb(0x14, 0x16, 0x1a);
const CARD: Color32 = Color32::from_rgb(0x1b, 0x1e, 0x23);
const CARD_HI: Color32 = Color32::from_rgb(0x23, 0x27, 0x2e);
const LINE: Color32 = Color32::from_rgb(0x2c, 0x31, 0x39);
const TEXT: Color32 = Color32::from_rgb(0xe6, 0xe8, 0xec);
const DIM: Color32 = Color32::from_rgb(0x8b, 0x91, 0x9c);
const ACCENT: Color32 = Color32::from_rgb(0x4c, 0x8d, 0xff);
const OK: Color32 = Color32::from_rgb(0x3f, 0xc0, 0x7a);
const WARN: Color32 = Color32::from_rgb(0xe5, 0xa1, 0x3a);
const ERR: Color32 = Color32::from_rgb(0xef, 0x5b, 0x5b);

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
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_fonts(&cc.egui_ctx);
        let mut style = (*cc.egui_ctx.style()).clone();
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = BG;
        style.visuals.window_fill = BG;
        style.visuals.override_text_color = Some(TEXT);
        style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
        style.visuals.selection.bg_fill = ACCENT.gamma_multiply(0.35);
        style.spacing.item_spacing = egui::vec2(10.0, 10.0);
        style.spacing.button_padding = egui::vec2(14.0, 7.0);
        cc.egui_ctx.set_style(style);

        logs::logi!("AirPlay for Windows 启动（AAC-LC 48k，WASAPI 回环采集）");

        Self {
            devices: BTreeMap::new(),
            selected: Vec::new(),
            discovering: false,
            discover_rx: None,
            handle: None,
            volume: 35,
            pending_volume: None,
            stereo: false,
            last_error: String::new(),
        }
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
                for (name, model, ip) in list {
                    self.devices.entry(ip).or_insert((name, model));
                    if !self.selected.contains(&ip) {
                        self.selected.push(ip);
                    }
                }
                logs::logi!("发现 {count} 台设备");
                self.discovering = false;
                self.discover_rx = None;
            }
        }
    }

    fn toggle(&mut self, ip: Ipv4Addr) {
        if let Some(pos) = self.selected.iter().position(|x| *x == ip) {
            self.selected.remove(pos);
        } else {
            self.selected.push(ip);
        }
    }

    fn start(&mut self) {
        if self.selected.is_empty() || self.handle.is_some() {
            return;
        }
        logs::logi!("勾选设备：{:?}", self.selected);
        self.last_error.clear();
        self.handle = Some(cast::start(self.selected.clone(), self.volume, self.stereo));
    }

    fn stop(&mut self) {
        if let Some(h) = &self.handle {
            h.stop_now();
            logs::logi!("已请求停止投送");
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_discover();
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
            }
        }

        let snapshot = self.handle.as_ref().map(|h| h.snapshot());
        let audio = self.handle.as_ref().map(|h| h.audio_snapshot());
        let casting = snapshot.as_ref().map(|s| s.phase != "已停止" && s.phase != "失败").unwrap_or(false);

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG).inner_margin(egui::Margin::same(22.0)))
            .show(ctx, |ui| {
                // 标题
                ui.horizontal(|ui| {
                    ui.label(RichText::new("AirPlay").size(24.0).strong());
                    ui.add_space(6.0);
                    ui.label(RichText::new("Windows 投送端 · 系统声音 → 小米音箱").size(12.5).color(DIM));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (label, color) = match snapshot.as_ref() {
                            Some(s) if s.phase == "投送中" => ("投送中", OK),
                            Some(s) if s.phase == "连接中" => ("连接中", WARN),
                            Some(s) if s.phase == "失败" => ("失败", ERR),
                            Some(s) if s.phase == "重连中" => ("重连中", WARN),
                            Some(_) => ("已停止", DIM),
                            None => ("未投送", DIM),
                        };
                        pill(ui, label, color);
                    });
                });

                ui.add_space(14.0);

                // 设备卡
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("输出设备").size(13.0).color(DIM));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(!self.discovering, egui::Button::new(
                                    RichText::new(if self.discovering { "扫描中…" } else { "重新扫描" }).size(12.5),
                                ))
                                .clicked()
                            {
                                self.discover(ctx);
                            }
                            ui.label(
                                RichText::new(format!("{} 台", self.devices.len()))
                                    .size(12.0)
                                    .color(DIM),
                            );
                        });
                    });
                    ui.add_space(6.0);

                    if self.devices.is_empty() {
                        ui.label(
                            RichText::new("还没有设备。确认电脑和音箱在同一个 Wi-Fi，点「重新扫描」。")
                                .size(12.5)
                                .color(DIM),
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

                        let fill = if checked { CARD_HI } else { CARD };
                        egui::Frame::none()
                            .fill(fill)
                            .rounding(Rounding::same(10.0))
                            .stroke(Stroke::new(1.0_f32, if checked { ACCENT.gamma_multiply(0.45) } else { LINE }))
                            .inner_margin(egui::Margin::symmetric(12.0, 9.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let mut is_on = checked;
                                    if ui.checkbox(&mut is_on, "").changed() && !casting {
                                        self.toggle(ip);
                                    }
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(&name).size(13.5));
                                        let sub = if model.is_empty() {
                                            ip.to_string()
                                        } else {
                                            format!("{} · {}", ip, model)
                                        };
                                        ui.label(RichText::new(sub).size(11.5).color(DIM));
                                    });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if let Some(st) = &stat {
                                                let lat = st
                                                    .latency_ms
                                                    .map(|v| format!("{v} ms"))
                                                    .unwrap_or_else(|| "— ms".into());
                                                ui.label(RichText::new(lat).size(11.5).color(DIM));
                                                let (txt, c) = if st.error.is_some() {
                                                    ("异常", ERR)
                                                } else if st.phase.contains("播放") {
                                                    ("投送中", OK)
                                                } else {
                                                    (st.phase.as_str(), WARN)
                                                };
                                                ui.label(RichText::new(txt).size(11.5).color(c));
                                            }
                                        },
                                    );
                                });
                            });
                        ui.add_space(6.0);
                    }
                });

                ui.add_space(12.0);

                // 控制卡
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new("系统音量（写音箱）").size(11.5).color(DIM));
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
                                    self.pending_volume = Some(v as u8);
                                }
                                ui.label(RichText::new(format!("{}%", self.volume)).size(12.5));
                            });
                        });

                        ui.add_space(22.0);
                        ui.vertical(|ui| {
                            ui.label(RichText::new("立体声组").size(11.5).color(DIM));
                            ui.add_enabled_ui(!casting, |ui| {
                                ui.checkbox(&mut self.stereo, RichText::new("前两台分左右").size(12.0));
                            });
                        });

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if casting {
                                if ui
                                    .add(egui::Button::new(RichText::new("停止投送").size(13.0)).fill(CARD_HI))
                                    .clicked()
                                {
                                    self.stop();
                                }
                            } else if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("开始投送").size(13.0).color(Color32::WHITE),
                                    )
                                    .fill(ACCENT)
                                    .min_size(egui::vec2(96.0, 30.0)),
                                )
                                .clicked()
                            {
                                self.start();
                            }
                        });
                    });

                    if let Some(p) = self.pending_volume.take() {
                        if let Some(h) = &self.handle {
                            h.set_volume(p);
                        }
                    }

                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);

                    let kbps = audio.as_ref().map(|a| a.kbps).unwrap_or(0.0);
                    let frames = audio.as_ref().map(|a| a.frames).unwrap_or(0);
                    let fmt = audio
                        .as_ref()
                        .filter(|a| a.sample_rate > 0)
                        .map(|a| format!("{}Hz {}ch {}bit", a.sample_rate, a.channels, a.bits))
                        .unwrap_or_else(|| "—".into());
                    let delay = snapshot.as_ref().map(|s| s.delay_ms).unwrap_or(0);
                    let elapsed = snapshot.as_ref().map(|s| s.elapsed_s).unwrap_or(0);

                    ui.horizontal_wrapped(|ui| {
                        metric(ui, "编码", "AAC-LC 48k · 192 kbps");
                        metric(ui, "实测码率", &format!("{kbps:.0} kbps"));
                        metric(ui, "采集", &fmt);
                        metric(ui, "目标延迟", &format!("{delay} ms"));
                        metric(ui, "已投送", &format!("{frames} 帧 / {elapsed}s"));
                    });

                    if !self.last_error.is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("上次失败：{}", self.last_error))
                                .size(12.0)
                                .color(ERR),
                        );
                    }
                    if let Some(s) = &snapshot {
                        if !s.error.is_empty() {
                            ui.add_space(6.0);
                            ui.label(RichText::new(format!("错误：{}", s.error)).size(12.0).color(ERR));
                        }
                    }
                });

                ui.add_space(12.0);

                // 日志
                card(ui, |ui| {
                    egui::CollapsingHeader::new(RichText::new("日志").size(13.0))
                        .default_open(false)
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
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
                                                .color(DIM),
                                        );
                                    }
                                });
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!("日志文件：{}", logs::log_path().display()))
                                    .size(10.5)
                                    .color(DIM),
                            );
                            if ui.small_button("复制日志路径").clicked() {
                                ui.output_mut(|o| {
                                    o.copied_text = logs::log_path().display().to_string()
                                });
                            }
                        });
                });
            });
    }
}

fn pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(color.gamma_multiply(0.16))
        .rounding(Rounding::same(20.0))
        .inner_margin(egui::Margin::symmetric(11.0, 4.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.5).color(color));
        });
}

fn metric(ui: &mut egui::Ui, key: &str, value: &str) {
    ui.vertical(|ui| {
        ui.label(RichText::new(key).size(10.5).color(DIM));
        ui.label(RichText::new(value).size(12.5).monospace());
    });
    ui.add_space(18.0);
}

fn card(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(CARD)
        .rounding(Rounding::same(14.0))
        .stroke(Stroke::new(1.0_f32, LINE))
        .inner_margin(egui::Margin::same(14.0))
        .show(ui, body);
}

fn install_fonts(ctx: &egui::Context) {
    let candidates = [
        "C:\\Windows\\Fonts\\simhei.ttf",
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\msyhl.ttc",
        "C:\\Windows\\Fonts\\simsun.ttc",
    ];
    let mut fonts = egui::FontDefinitions::default();
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("cjk".to_owned(), egui::FontData::from_owned(bytes));
            if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                list.insert(0, "cjk".to_owned());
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