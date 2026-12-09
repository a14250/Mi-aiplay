//! AirPlay for Windows —— 把电脑的系统声音投送到局域网的米家音箱。
//!
//! 链路：WASAPI 回环采集 → 重采样 48k/16bit 立体声 → Media Foundation AAC-LC
//! → cozyting-core（mDNS 发现 / 8899 控制 / WFD RTSP / RTP-MPEGTS / 多箱时间线）。

#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod audio;
mod cast;
mod logs;

fn main() -> eframe::Result<()> {
    logs::init_file();
    logs::logi!("启动：AirPlay v{}", env!("CARGO_PKG_VERSION"));

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([900.0, 720.0])
            .with_min_inner_size([760.0, 560.0])
            .with_title("AirPlay"),
        ..Default::default()
    };

    eframe::run_native(
        "AirPlay",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}