//! AirPlay for Windows —— 把电脑的系统声音投送到局域网的米家音箱。
//!
//! 链路：WASAPI 回环采集 → 重采样 48k/16bit 立体声 → Media Foundation AAC-LC
//! → cozyting-core（mDNS 发现 / 8899 控制 / WFD RTSP / RTP-MPEGTS / 多箱时间线）。
//!
//! Copyright (c) 2026 a14250。本文件为 cozyting Fork 修改模块，
//! 基于 JasirVoriya/cozyting (AGPL-3.0-only)，以 AGPL-3.0-only 授权。

#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod audio;
mod cast;
mod logs;
mod settings;

fn main() -> eframe::Result<()> {
    logs::init_file();

    // windows 子系统没有控制台，panic 和 run_native 错误都落到日志文件，便于回传定位。
    std::panic::set_hook(Box::new(|info| {
        logs::loge!("panic：{info}");
    }));
    logs::logi!("启动：AirPlay v{}", env!("CARGO_PKG_VERSION"));

    // 单实例：第二次启动直接静默退出，避免两个回环采集 / 两条会话投到同一台音箱。
    #[cfg(windows)]
    if already_running() {
        logs::logw!("检测到已有实例在运行，本次启动退出");
        return Ok(());
    }

    let saved = settings::Settings::load();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([saved.win_w, saved.win_h])
            .with_min_inner_size([760.0_f32, 560.0_f32])
            .with_title("AirPlay"),
        ..Default::default()
    };

    let result = eframe::run_native(
        "AirPlay",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    );
    if let Err(e) = &result {
        logs::loge!("run_native 失败：{e:?}");
    }

    // 兜底：App 的 Drop 没跑到（panic / 异常退出）时，这里再补一次拆流，
    // 否则音箱会停在 mirroring 态，手机自带 MiPlay 投送搜不到它。
    let leftover = settings::Settings::load().pending_teardown;
    if !leftover.is_empty() {
        logs::logw!("退出后仍有未拆流的音箱：{leftover:?} → 补一次");
        cast::teardown(&leftover);
        let mut s = settings::Settings::load();
        s.pending_teardown.clear();
        s.save();
    }
    result
}

#[cfg(windows)]
fn already_running() -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows::Win32::System::Threading::CreateMutexW;
    unsafe {
        let wide: Vec<u16> = "Global\\AirPlay-SingleInstance-v1"
            .encode_utf16()
            .chain(std::iter::once(0u16))
            .collect();
        let name = PCWSTR(wide.as_ptr());
        match CreateMutexW(None, false, name) {
            Ok(_) => GetLastError() == ERROR_ALREADY_EXISTS,
            Err(_) => false,
        }
    }
}
