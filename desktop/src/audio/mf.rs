//! Media Foundation AAC-LC 编码器：PCM16 48k 立体声 → 裸 AAC AU（无 ADTS）。
//!
//! 用系统自带的 AAC MFT（Windows 7 起随系统提供），不额外带任何二进制。

use windows::core::GUID;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

/// CMSAACEncMFT {93AF0C51-2275-45D2-A35B-F2BA21CAED00}
const CLSID_CMSAACENC_MFT: GUID = GUID::from_u128(0x93AF0C51_2275_45D2_A35B_F2BA21CAED00);
const PTS_STEP_100NS: i64 = 213_333; // 1024 / 48000 s
const IN_FRAMES: u32 = 1024;

pub struct Encoder {
    transform: IMFTransform,
    pts: i64,
    provides_samples: bool,
}

impl Encoder {
    pub fn new(bitrate_bps: u32) -> Result<Self, String> {
        unsafe {
            let _ = MFStartup(MF_VERSION, 0);
        }
        // 不同机器上的 AAC MFT 对码率/profile 的接受度略有差异，逐档回退。
        let mut last_err = String::new();
        for bitrate in [bitrate_bps, 128_000, 96_000] {
            for profile in [Some(0x29u32), None] {
                match unsafe { Self::build(bitrate, profile) } {
                    Ok(enc) => return Ok(enc),
                    Err(e) => last_err = e,
                }
            }
        }
        Err(last_err)
    }

    unsafe fn build(bitrate_bps: u32, profile: Option<u32>) -> Result<Self, String> {
        unsafe {

            let transform: IMFTransform =
                CoCreateInstance(&CLSID_CMSAACENC_MFT, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| format!("CoCreateInstance(AAC MFT)：{e}"))?;

            let input = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType: {e}"))?;
            input
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
                .map_err(|e| format!("输入的 major type：{e}"))?;
            input
                .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)
                .map_err(|e| format!("输入子类型：{e}"))?;
            input.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2).ok();
            input.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000).ok();
            input.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).ok();
            input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4).ok();
            input.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 192_000).ok();
            input.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1).ok();
            transform
                .SetInputType(0, &input, 0)
                .map_err(|e| format!("SetInputType：{e}"))?;

            let output = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType: {e}"))?;
            output
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
                .map_err(|e| format!("输出的 major type：{e}"))?;
            output
                .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)
                .map_err(|e| format!("输出子类型：{e}"))?;
            output.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2).ok();
            output.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000).ok();
            output.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).ok();
            output
                .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bitrate_bps / 8)
                .ok();
            // 0 = 原始 AAC（不带 ADTS 头），协议侧自己加 ADTS。
            output.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0).ok();
            // AAC-LC，profile level 0x29 是系统 AAC MFT 的常规值；不接受时留空让 MFT 自选。
            if let Some(p) = profile {
                output
                    .SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, p)
                    .ok();
            }
            transform
                .SetOutputType(0, &output, 0)
                .map_err(|e| format!("SetOutputType：{e}"))?;

            let info = transform
                .GetOutputStreamInfo(0)
                .map_err(|e| format!("GetOutputStreamInfo：{e}"))?;
            let provides_samples = info.dwFlags
                & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32
                    | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32)
                != 0;

            Ok(Self {
                transform,
                pts: 0,
                provides_samples,
            })
        }
    }

    /// 输入一帧 1024 采样（立体声交错 i16，长度 2048），返回本次能取出的 AU。
    pub fn encode(&mut self, pcm: &[i16]) -> Result<Vec<Vec<u8>>, String> {
        if pcm.len() < (IN_FRAMES * 2) as usize {
            return Ok(Vec::new());
        }
        unsafe {
            let bytes = std::slice::from_raw_parts(
                pcm.as_ptr() as *const u8,
                (IN_FRAMES * 2) as usize * 2,
            );
            let buffer = MFCreateMemoryBuffer(bytes.len() as u32)
                .map_err(|e| format!("MFCreateMemoryBuffer: {e}"))?;
            let mut ptr = std::ptr::null_mut();
            buffer
                .Lock(&mut ptr, None, None)
                .map_err(|e| format!("Lock: {e}"))?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            buffer.SetCurrentLength(bytes.len() as u32).ok();
            buffer.Unlock().ok();

            let sample = MFCreateSample().map_err(|e| format!("MFCreateSample: {e}"))?;
            sample.AddBuffer(&buffer).map_err(|e| format!("AddBuffer: {e}"))?;
            sample.SetSampleTime(self.pts).ok();
            sample.SetSampleDuration(PTS_STEP_100NS).ok();
            self.pts += PTS_STEP_100NS;

            self.transform
                .ProcessInput(0, &sample, 0)
                .map_err(|e| format!("ProcessInput: {e}"))?;
        }
        self.drain()
    }

    fn drain(&mut self) -> Result<Vec<Vec<u8>>, String> {
        let mut out = Vec::new();
        unsafe {
            loop {
                let mut data = MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: Default::default(),
                    dwStatus: 0,
                    pEvents: Default::default(),
                };
                if !self.provides_samples {
                    let buffer = MFCreateMemoryBuffer(32 * 1024)
                        .map_err(|e| format!("MFCreateMemoryBuffer(out): {e}"))?;
                    let sample = MFCreateSample().map_err(|e| format!("MFCreateSample(out): {e}"))?;
                    sample.AddBuffer(&buffer).map_err(|e| format!("AddBuffer(out): {e}"))?;
                    data.pSample = std::mem::ManuallyDrop::new(Some(sample));
                }

                let mut status = 0u32;
                let mut bufs = [data];
                let res = self.transform.ProcessOutput(0, &mut bufs, &mut status);
                let sample = std::mem::ManuallyDrop::take(&mut bufs[0].pSample);
                if let Err(e) = res {
                    let code = e.code();
                    if code == MF_E_TRANSFORM_NEED_MORE_INPUT || code == MF_E_TRANSFORM_STREAM_CHANGE {
                        break;
                    }
                    return Err(format!("ProcessOutput：{e}"));
                }

                if let Some(sample) = sample {
                    let mut ptr = std::ptr::null_mut();
                    let buf = sample
                        .ConvertToContiguousBuffer()
                        .map_err(|e| format!("ConvertToContiguousBuffer: {e}"))?;
                    let len = buf.GetCurrentLength().unwrap_or(0);
                    if len > 0 {
                        buf.Lock(&mut ptr, None, None).ok();
                        if !ptr.is_null() {
                            out.push(std::slice::from_raw_parts(ptr, len as usize).to_vec());
                        }
                        buf.Unlock().ok();
                    }
                }
            }
        }
        Ok(out)
    }
}