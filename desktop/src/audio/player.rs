//! 本地音乐文件播放器：扫描文件夹 → symphonia 解码 → 48k 立体声 PCM
//! → 复用 MediaFoundation AAC-LC 编码 → 推 AU 给 core。
//!
//! 与 WASAPI 系统环回并列的另一条投送源：选「本地音乐」时，采集线程跑这里的解码线程。
//!
//! Copyright (c) 2026 a14250。本文件为 cozyting Fork 新增模块，
//! 基于 JasirVoriya/cozyting (AGPL-3.0-only)，以 AGPL-3.0-only 授权。

use super::{AudioStatus, LocalMonitor, ProbeShared, Resampler, SAMPLE_RATE};
use cozyting_core::session::CapturedAu;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// 循环模式：关 / 列表循环 / 单曲循环。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

/// 一首曲目。
#[derive(Clone, Debug, Default)]
pub struct Track {
    pub path: String,
    pub title: String,
    #[allow(dead_code)]
    pub artist: String,
}

/// 一行歌词：`time_ms` 为 LRC 时间戳（0 = 纯文本行，无时间对齐）。
#[derive(Clone, Debug, Default)]
pub struct LyricLine {
    pub time_ms: u64,
    pub text: String,
}

/// 解析一段内嵌 LRC / 纯文本歌词为带时间戳的行序列。
/// 支持 `[mm:ss.xx]` 与 `[mm:ss]`，一行可含多个时间戳；无时间戳的行按 0 处理。
fn parse_lyrics(raw: &str) -> Vec<LyricLine> {
    let mut out: Vec<LyricLine> = Vec::new();
    for line in raw.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        // 截取所有 [mm:ss.xx] 时间戳，剩余文本为歌词。
        let mut rest = line.to_string();
        let mut times: Vec<u64> = Vec::new();
        while let Some(open) = rest.find('[') {
            let Some(close) = rest[open..].find(']') else { break };
            let close = open + close;
            let tag = &rest[open + 1..close];
            if let Some(ms) = parse_lrc_time(tag) {
                times.push(ms);
            }
            rest.replace_range(open..=close, "");
        }
        let text = rest.trim().to_string();
        if text.is_empty() && times.is_empty() {
            continue;
        }
        if times.is_empty() {
            out.push(LyricLine { time_ms: 0, text });
        } else {
            for t in times {
                out.push(LyricLine { time_ms: t, text: text.clone() });
            }
        }
    }
    out.sort_by_key(|l| l.time_ms);
    out
}

/// 解析 `mm:ss.xx` / `mm:ss` 为毫秒；非法返回 None。
fn parse_lrc_time(tag: &str) -> Option<u64> {
    let mut parts = tag.split(':');
    let min: f64 = parts.next()?.parse().ok()?;
    let sec: f64 = parts.next()?.parse().ok()?;
    Some(((min * 60.0 + sec) * 1000.0) as u64)
}

/// 从音轨标签里提取内嵌歌词（标准 Lyrics 键，或 LYRICS/USLT/SYLT/UNSYNCED 等非标准键）。
fn extract_lyrics(tags: &[symphonia::core::meta::Tag]) -> Vec<LyricLine> {
    use symphonia::core::meta::{StandardTagKey, Value};
    for tag in tags {
        let k = tag.key.to_uppercase();
        let matches_key = k.contains("LYRICS")
            || k.contains("USLT")
            || k.contains("SYLT")
            || k.contains("UNSYNCED");
        let is_lyric = tag.std_key == Some(StandardTagKey::Lyrics) || matches_key;
        if is_lyric {
            if let Value::String(s) = &tag.value {
                let lines = parse_lyrics(s);
                if !lines.is_empty() {
                    return lines;
                }
            }
        }
    }
    Vec::new()
}

/// 仅打开文件提取内嵌歌词标签（不解码音频），暂停态也能展示当前曲歌词。
pub fn load_lyric_lines(path: &str) -> Vec<LyricLine> {
    // 1) 外部同名 .lrc 优先（与音频同目录、同主名、扩展名 .lrc）。
    let lrc_path = std::path::Path::new(path).with_extension("lrc");
    if let Ok(raw) = std::fs::read_to_string(&lrc_path) {
        let lines = parse_lyrics(&raw);
        if !lines.is_empty() {
            return lines;
        }
    }
    // 2) 内嵌歌词标签（USLT/LYRICS/...）。
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;
    let Ok(file) = std::fs::File::open(path) else { return Vec::new() };
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = std::path::Path::new(path).extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let Ok(mut probed) = symphonia::default::get_probe().format(
        &hint,
        mss,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    ) else {
        return Vec::new();
    };
    let mut format = probed.format;
    let mut tags: Vec<symphonia::core::meta::Tag> = format
        .metadata()
        .current()
        .map(|r| r.tags().to_vec())
        .unwrap_or_default();
    if let Some(m) = probed.metadata.get() {
        if let Some(rev) = m.current() {
            tags.extend(rev.tags().iter().cloned());
        }
    }
    extract_lyrics(&tags)
}

/// 播放器共享状态：UI 读写控制，解码线程读写进度。
#[derive(Default)]
pub struct PlayerState {
    pub folder: String,
    pub tracks: Vec<Track>,
    pub current: Option<usize>,
    /// 已选曲目且处于播放态（false = 暂停）。
    pub playing: bool,
    pub repeat: RepeatMode,
    pub position_ms: u64,
    pub total_ms: u64,
    /// 待跳转的目标位置（ms）；UI 点/拖进度条写入，解码线程消费后清空。
    pub seek_ms: Option<u64>,
    /// 当前曲目内嵌歌词（解码时从标签提取）。
    pub lyrics: Vec<LyricLine>,
}

const AUDIO_EXTS: &[&str] = &[
    "mp3", "flac", "wav", "m4a", "aac", "ogg", "opus", "mp4", "m4b", "wma", "ape",
];

fn ext_of(path: &str) -> Option<String> {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
}

/// 递归扫描目录，收集受支持的音频文件，按文件名排序。
pub fn scan_folder(dir: &str) -> Vec<Track> {
    let mut tracks = Vec::new();
    walk_dir(dir, &mut tracks);
    tracks.sort_by(|a, b| a.title.cmp(&b.title));
    tracks
}

fn walk_dir(dir: &str, out: &mut Vec<Track>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(p) = path.to_str() {
                walk_dir(p, out);
            }
            continue;
        }
        let Some(p) = path.to_str().map(|s| s.to_string()) else { continue };
        let Some(ext) = ext_of(&p) else { continue };
        if !AUDIO_EXTS.contains(&ext.as_str()) {
            continue;
        }
        let title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("未知曲目")
            .to_string();
        out.push(Track {
            path: p,
            title,
            artist: String::new(),
        });
    }
}

impl PlayerState {
    pub fn new() -> Self {
        Self::default()
    }

    /// 重新扫描当前文件夹并重置曲目索引。
    pub fn rescan(&mut self) {
        self.tracks = scan_folder(&self.folder);
        self.current = if self.tracks.is_empty() { None } else { Some(0) };
        self.position_ms = 0;
        self.total_ms = 0;
        self.seek_ms = None;
        self.lyrics.clear();
    }

    #[allow(dead_code)]
    pub fn select(&mut self, idx: usize) {
        if idx < self.tracks.len() {
            self.current = Some(idx);
            self.position_ms = 0;
            self.seek_ms = None;
            self.playing = true;
        }
    }

    pub fn toggle_play(&mut self) {
        if self.current.is_some() {
            self.playing = !self.playing;
        }
    }

    pub fn next(&mut self) {
        let Some(cur) = self.current else { return };
        if self.tracks.is_empty() { return };
        let n = (cur + 1) % self.tracks.len();
        self.current = Some(n);
        self.position_ms = 0;
        self.seek_ms = None;
        self.playing = true;
    }

    pub fn prev(&mut self) {
        let Some(cur) = self.current else { return };
        if self.tracks.is_empty() { return };
        let n = if cur == 0 { self.tracks.len() - 1 } else { cur - 1 };
        self.current = Some(n);
        self.position_ms = 0;
        self.seek_ms = None;
        self.playing = true;
    }
}

/// 解码线程入口：把 `state` 当前曲目解成 AAC AU 推给 `tx`。
/// 曲目自然播完 / 手动切歌 / 停止请求时退出单轮，再按循环模式推进。
#[cfg(windows)]
pub fn run_file_source(
    tx: SyncSender<CapturedAu>,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<AudioStatus>>,
    monitor: Option<Arc<Mutex<LocalMonitor>>>,
    probe: Option<Arc<ProbeShared>>,
    bitrate_bps: u32,
    state: Arc<Mutex<PlayerState>>,
) -> Result<(), String> {
    let mut encoder = match super::mf::Encoder::new(bitrate_bps) {
        Ok(enc) => enc,
        Err(e) => {
            if let Ok(mut s) = status.lock() {
                s.error = format!("AAC 编码器：{e}");
                s.running = false;
            }
            crate::logs::loge!("本地播放器 AAC 编码器失败：{e}");
            return Err(e);
        }
    };

    if let Ok(mut s) = status.lock() {
        s.running = true;
        s.device = "本地音乐文件".into();
        s.sample_rate = SAMPLE_RATE;
        s.channels = 2;
        s.bits = 16;
    }

    let mut bytes_total: u64 = 0;
    let mut frames_total: u64 = 0;
    let mut fail_streak: u32 = 0;
    let mut lyric_for: Option<usize> = None;

    while !stop.load(Relaxed) {
        let (cur, playing, repeat) = {
            let s = state.lock().unwrap();
            (s.current, s.playing, s.repeat)
        };
        let Some(cur) = cur else {
            std::thread::sleep(Duration::from_millis(120));
            continue;
        };
        if !playing {
            // 暂停态也预读当前曲内嵌歌词，切歌后不必等开播才显示。
            if lyric_for != Some(cur) {
                let track = state.lock().unwrap().tracks.get(cur).cloned();
                if let Some(track) = track {
                    let lines = load_lyric_lines(&track.path);
                    crate::logs::logi!("内嵌歌词：{} 行", lines.len());
                    if let Ok(mut s) = state.lock() {
                        s.lyrics = lines;
                    }
                    lyric_for = Some(cur);
                }
            }
            std::thread::sleep(Duration::from_millis(120));
            continue;
        }
        let track = state.lock().unwrap().tracks.get(cur).cloned();
        let Some(track) = track else { break };

        let outcome = decode_one(
            &track.path,
            cur,
            &tx,
            &stop,
            &state,
            &mut encoder,
            &monitor,
            &probe,
            &mut bytes_total,
            &mut frames_total,
        );

        match outcome {
            // 手动切歌：UI 已改 current，直接进入下一轮按新曲目处理。
            DecodeOutcome::Switched => {
                fail_streak = 0;
                continue;
            }
            // 停止请求：退出线程。
            DecodeOutcome::Stopped => break,
            // 暂停：保留当前进度，不切歌，回到顶层等待恢复播放。
            DecodeOutcome::Paused => {
                fail_streak = 0;
                continue;
            }
            // 解码失败：跳过坏文件；连续失败则停播，避免空转刷日志。
            DecodeOutcome::Error(e) => {
                fail_streak += 1;
                crate::logs::logw!("曲目解码失败：{track}：{e}", track = track.title);
                if fail_streak >= 5 {
                    let mut s = state.lock().unwrap();
                    s.playing = false;
                    crate::logs::loge!("连续 {fail_streak} 首解码失败，播放器已暂停");
                    break;
                }
                state.lock().unwrap().next();
                std::thread::sleep(Duration::from_millis(120));
            }
            // 自然播完：按循环模式推进。
            DecodeOutcome::Ended => {
                fail_streak = 0;
                advance_after_end(&state, repeat, true);
            }
        }

        if let Ok(mut s) = status.lock() {
            s.frames = frames_total;
            s.bytes = bytes_total;
        }
    }

    if let Ok(mut s) = status.lock() {
        s.running = false;
    }
    crate::logs::logi!("本地播放器结束：共 {frames_total} 帧 / {bytes_total} 字节");
    Ok(())
}

/// 曲目自然结束或失败后，按循环模式推进 current。
fn advance_after_end(state: &Arc<Mutex<PlayerState>>, repeat: RepeatMode, ended: bool) {
    let mut s = state.lock().unwrap();
    match repeat {
        RepeatMode::One => {
            // 单曲循环：回到本曲起点，保持播放。
            s.position_ms = 0;
        }
        RepeatMode::All => {
            s.next();
        }
        RepeatMode::Off => {
            if ended {
                s.playing = false;
            }
        }
    }
}

enum DecodeOutcome {
    Ended,
    Switched,
    Stopped,
    Paused,
    Error(String),
}

/// 解码单首曲目到 EOF；期间检查切歌 / 停止。
#[cfg(windows)]
fn decode_one(
    path: &str,
    cur: usize,
    tx: &SyncSender<CapturedAu>,
    stop: &Arc<AtomicBool>,
    state: &Arc<Mutex<PlayerState>>,
    encoder: &mut super::mf::Encoder,
    monitor: &Option<Arc<Mutex<LocalMonitor>>>,
    probe: &Option<Arc<ProbeShared>>,
    bytes_total: &mut u64,
    frames_total: &mut u64,
) -> DecodeOutcome {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::DecoderOptions;
    use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;
    use symphonia::core::units::Time;

    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) => return DecodeOutcome::Error(e.to_string()),
    };
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
    {
        hint.with_extension(ext);
    }
    let mut probed = match symphonia::default::get_probe().format(
        &hint,
        mss,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    ) {
        Ok(p) => p,
        Err(e) => return DecodeOutcome::Error(e.to_string()),
    };
    let mut format = probed.format;
    // 标签既可能在容器流内（format.metadata），也可能在探测期元数据（probed.metadata），两者合并提取。
    let mut lyric_tags: Vec<symphonia::core::meta::Tag> = format
        .metadata()
        .current()
        .map(|r| r.tags().to_vec())
        .unwrap_or_default();
    if let Some(probed_meta) = probed.metadata.get() {
        if let Some(rev) = probed_meta.current() {
            lyric_tags.extend(rev.tags().iter().cloned());
        }
    }
    // 进度恢复 / 跳转：打开文件后先定位到目标位置。seek_ms 是 UI 主动跳转；
    // position_ms > 0 是暂停后恢复播放，从断点继续。放在取 track 之前，避免
    // format 的可变（seek）/ 不可变（default_track）借用冲突。
    let start_ms = {
        let s = state.lock().unwrap();
        s.seek_ms.or(if s.position_ms > 0 {
            Some(s.position_ms)
        } else {
            None
        })
    };
    let start_ms = start_ms.unwrap_or(0);
    if start_ms > 0 {
        let t = Time {
            seconds: start_ms / 1000,
            frac: ((start_ms % 1000) as f64) / 1000.0,
        };
        match format.seek(SeekMode::Accurate, SeekTo::Time { time: t, track_id: None }) {
            Ok(_) => crate::logs::logi!("跳转到 {start_ms}ms"),
            Err(e) => crate::logs::logw!("seek 失败，从头播放：{e}"),
        }
    }

    let track = match format.default_track() {
        Some(t) => t,
        None => return DecodeOutcome::Error("无可用音轨".into()),
    };
    let mut decoder = match symphonia::default::get_codecs().make(
        &track.codec_params,
        &DecoderOptions::default(),
    ) {
        Ok(d) => d,
        Err(e) => return DecodeOutcome::Error(e.to_string()),
    };

    let src_rate = track.codec_params.sample_rate.unwrap_or(SAMPLE_RATE);
    let lyrics = extract_lyrics(&lyric_tags);

    if let Ok(mut s) = state.lock() {
        if let Some(n) = track.codec_params.n_frames {
            s.total_ms = n * 1000 / src_rate.max(1) as u64;
        }
        s.position_ms = start_ms;
        s.seek_ms = None;
        s.lyrics = lyrics;
        crate::logs::logi!("内嵌歌词：{} 行", s.lyrics.len());
    }
    let mut resampler = Resampler::new(src_rate);
    let mut pcm: Vec<i16> = Vec::with_capacity(1024 * 2 * 4);
    // 进度基数按起点折算，避免进度条从 0 跳回。
    let mut decoded_frames: u64 = start_ms * src_rate as u64 / 1000;

    while !stop.load(Relaxed) {
        // 切歌检测：UI 把 current 改成了别的索引。
        {
            let s = state.lock().unwrap();
            if s.current != Some(cur) {
                return DecodeOutcome::Switched;
            }
            // 暂停：立即退出解码循环，保留进度等恢复。
            if !s.playing {
                return DecodeOutcome::Paused;
            }
        }

        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(symphonia::core::errors::Error::IoError(ref e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(e) => return DecodeOutcome::Error(e.to_string()),
        };

        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(e) => return DecodeOutcome::Error(e.to_string()),
        };
        let rate = decoded.spec().rate;
        let chans = decoded.spec().channels.count();
        let cap = decoded.capacity();
        let mut buf = SampleBuffer::<f32>::new(cap as u64, *decoded.spec());
        buf.copy_interleaved_ref(decoded);
        let samples = buf.samples();

        let mut stereo: Vec<[f32; 2]> = Vec::with_capacity(samples.len() / chans.max(1));
        for c in samples.chunks(chans.max(1)) {
            let l = c[0];
            let r = if chans >= 2 { c[1] } else { l };
            stereo.push([l, r]);
        }
        resampler.push(&stereo, &mut pcm);

        // 进度回写（按解码帧数估算）。
        decoded_frames += stereo.len() as u64;
        if let Ok(mut s) = state.lock() {
            s.position_ms = decoded_frames * 1000 / rate.max(1) as u64;
        }

        // 每满 1024 帧编码一帧 AU。
        super::flush_pcm(
            &mut pcm,
            encoder,
            tx,
            monitor,
            probe,
            bytes_total,
            frames_total,
        );
    }

    if stop.load(Relaxed) {
        return DecodeOutcome::Stopped;
    }
    DecodeOutcome::Ended
}
