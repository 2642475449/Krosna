//! 短音频按时间分桶计算峰值。失败或超长文件仍可使用普通进度条。
use super::Update;
use async_channel::Sender;
use std::{
    path::Path,
    time::{Duration, Instant},
};
use windows::{
    core::{Result, HSTRING},
    Win32::{
        Media::MediaFoundation::*,
        System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED},
    },
};

struct Foundation;
impl Drop for Foundation {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}

const BINS: usize = 360;

pub(super) fn load(path: &Path, duration: i64, tx: &Sender<Update>) -> Result<()> {
    // 初始化和反初始化在同一后台线程。只对选定的本地文件读取第一条音轨。
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
        let _apt = super::super::Apartment;
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
        let _mf = Foundation;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), None)?;
        let track = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let format = MFCreateMediaType()?;
        format.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        format.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        reader.SetCurrentMediaType(track, None, &format)?;
        let mut peaks = vec![0f32; BINS];
        let started = Instant::now();
        let mut remaining = 384 * 1024 * 1024usize;
        loop {
            if tx.is_closed() || started.elapsed() > Duration::from_secs(10) {
                return Ok(());
            }
            let (mut flags, mut time, mut sample) = (0, 0, None);
            reader.ReadSample(
                track,
                0,
                None,
                Some(&mut flags),
                Some(&mut time),
                Some(&mut sample),
            )?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            let buffer = sample.ConvertToContiguousBuffer()?;
            let len = buffer.GetCurrentLength()? as usize;
            if len > remaining {
                return Ok(());
            }
            remaining -= len;
            if len == 0 {
                continue;
            }
            let span = sample.GetSampleDuration().unwrap_or(0).max(0);
            let (mut ptr, mut n) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut ptr, None, Some(&mut n))?;
            // 仅在 Lock 与 Unlock 之间访问媒体缓冲区，字节数使用实际有效长度。
            if !ptr.is_null() && n > 0 {
                let data = std::slice::from_raw_parts(ptr, n as usize);
                let start = time as f64 * BINS as f64 / duration as f64;
                let step = span as f64 * BINS as f64 / duration as f64 * 4. / n as f64;
                for (i, c) in data.chunks_exact(4).enumerate() {
                    let v = f32::from_le_bytes([c[0], c[1], c[2], c[3]]).abs().min(1.);
                    let bin = ((start + i as f64 * step) as usize).min(BINS - 1);
                    peaks[bin] = peaks[bin].max(v);
                }
            }
            buffer.Unlock()?;
        }
        let max = peaks.iter().copied().fold(0.0001, f32::max);
        for p in &mut peaks {
            *p = (*p / max).sqrt();
        }
        let _ = tx.send_blocking(Update::Wave(peaks.into()));
        Ok(())
    }
}
