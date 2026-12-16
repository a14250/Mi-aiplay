//! WASAPI 回环采集：抓默认播放设备正在输出的混音（系统声音），含静音补帧保活。
//!
//! Copyright (c) 2026 a14250。本文件为 cozyting Fork 修改模块，
//! 基于 JasirVoriya/cozyting (AGPL-3.0-only)，以 AGPL-3.0-only 授权。

use super::{BitrateMeter, AudioStatus, LocalMonitor, ProbeShared, FRAME_SAMPLES, SAMPLE_RATE};
use crate::logs::{loge, logi, logw};
use cozyting_core::session::CapturedAu;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};

const SILENCE_KEEPALIVE: Duration = Duration::from_millis(120);

pub fn run(
    tx: SyncSender<CapturedAu>,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<AudioStatus>>,
    monitor: Option<Arc<Mutex<LocalMonitor>>>,
    probe: Option<Arc<ProbeShared>>,
    bitrate_bps: u32,
) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| format!("MMDeviceEnumerator: {e}"))?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| format!("默认播放设备: {e}"))?;
        let client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| format!("Activate(IAudioClient): {e}"))?;
        let fmt_ptr = client.GetMixFormat().map_err(|e| format!("GetMixFormat: {e}"))?;
        if fmt_ptr.is_null() {
            return Err("GetMixFormat 返回空".into());
        }
        let fmt = *fmt_ptr;
        let in_rate = fmt.nSamplesPerSec;
        let in_ch = fmt.nChannels;
        let bits = fmt.wBitsPerSample;

        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                4_000_000,
                0,
                fmt_ptr,
                None,
            )
            .map_err(|e| format!("Initialize(loopback): {e}"))?;

        let capture: IAudioCaptureClient = client
            .GetService()
            .map_err(|e| format!("GetService(IAudioCaptureClient): {e}"))?;

        let mut encoder = super::mf::Encoder::new(bitrate_bps).map_err(|e| format!("AAC 编码器: {e}"))?;

        if let Ok(mut s) = status.lock() {
            s.device = "默认播放设备（系统声音回环）".into();
            s.sample_rate = in_rate;
            s.channels = in_ch;
            s.bits = bits;
            s.running = true;
            s.error.clear();
        }
        logi!("WASAPI 回环就绪：{in_rate}Hz {in_ch}ch {bits}bit");

        client.Start().map_err(|e| format!("Start: {e}"))?;

        let mut resampler = super::Resampler::new(in_rate);
        let mut pcm: Vec<i16> = Vec::with_capacity(FRAME_SAMPLES * 2 * 4);
        let mut meter = BitrateMeter::new();
        let mut bytes_total = 0u64;
        let mut frames_total = 0u64;
        let mut last_emit = Instant::now();
        let mut warned_rate = false;

        while !stop.load(Ordering::Relaxed) {
            let packet = match capture.GetNextPacketSize() {
                Ok(n) => n,
                Err(_) => {
                    logw!("GetNextPacketSize 失败，采集流可能已失效");
                    break;
                }
            };
            if packet == 0 {
                std::thread::sleep(Duration::from_millis(4));
                if last_emit.elapsed() >= SILENCE_KEEPALIVE {
                    // 系统无声：按 21.3ms 节奏补静音帧，避免音箱侧判定超时断流。
                    while last_emit.elapsed() >= Duration::from_millis(21) {
                        pcm.resize(FRAME_SAMPLES * 2, 0);
                        flush_frames(&mut pcm, &mut encoder, &tx, &mut bytes_total, &mut frames_total, &monitor, &probe)?;
                        last_emit += Duration::from_millis(21);
                    }
                }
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
                match bits {
                    32 => {
                        let src = std::slice::from_raw_parts(data as *const f32, n * in_ch as usize);
                        let stereo = to_stereo_f32(src, in_ch as usize);
                        resampler.push(&stereo, &mut pcm);
                    }
                    16 => {
                        let src = std::slice::from_raw_parts(data as *const i16, n * in_ch as usize);
                        let mut tmp = Vec::with_capacity(n * 2);
                        for f in src.chunks_exact(in_ch as usize) {
                            let l = f[0] as f32 / 32768.0;
                            let r = if in_ch >= 2 { f[1] as f32 / 32768.0 } else { l };
                            tmp.push([l, r]);
                        }
                        resampler.push(&tmp, &mut pcm);
                    }
                    other => {
                        if !warned_rate {
                            logw!("不支持的混音位深 {other}bit，无法采集");
                            warned_rate = true;
                        }
                    }
                }
            }
            let _ = capture.ReleaseBuffer(frames);
            last_emit = Instant::now();
            flush_frames(&mut pcm, &mut encoder, &tx, &mut bytes_total, &mut frames_total, &monitor, &probe)?;

            if let Ok(mut s) = status.lock() {
                s.frames = frames_total;
                s.kbps = meter.kbps;
            }
            meter.account(bytes_total);
            if let Ok(mut s) = status.lock() {
                s.kbps = meter.kbps;
            }
        }

        let _ = client.Stop();
        if let Ok(mut s) = status.lock() {
            s.running = false;
        }
        logi!("采集结束：共 {frames_total} 帧 / {bytes_total} 字节");
        Ok(())
    }
}

fn to_stereo_f32(src: &[f32], ch: usize) -> Vec<[f32; 2]> {
    if ch == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(src.len() / ch);
    for f in src.chunks_exact(ch) {
        let l = f[0];
        let r = if ch >= 2 { f[1] } else { l };
        out.push([l, r]);
    }
    out
}

fn flush_frames(
    pcm: &mut Vec<i16>,
    encoder: &mut super::mf::Encoder,
    tx: &SyncSender<CapturedAu>,
    bytes_total: &mut u64,
    frames_total: &mut u64,
    monitor: &Option<Arc<Mutex<LocalMonitor>>>,
    probe: &Option<Arc<ProbeShared>>,
) -> Result<(), String> {
    const CHUNK: usize = FRAME_SAMPLES * 2;
    while pcm.len() >= CHUNK {
        let frame: Vec<i16> = pcm.drain(..CHUNK).collect();
        if let Some(m) = monitor {
            if let Ok(m) = m.lock() {
                m.write_i16(&frame);
            }
        }
        if let Some(p) = probe {
            p.push_ref_i16(&frame);
        }
        match encoder.encode(&frame) {
            Ok(aus) => {
                for au in aus {
                    *bytes_total += au.len() as u64;
                    let pkt = CapturedAu {
                        capture_us: cozyting_core::clock::now_us(),
                        aac: au,
                    };
                    if tx.send(pkt).is_err() {
                        return Err("投送通道已关闭".into());
                    }
                    *frames_total += 1;
                }
            }
            Err(e) => {
                loge!("AAC 编码失败：{e}");
                return Err(e);
            }
        }
    }
    let _ = SAMPLE_RATE;
    Ok(())
}