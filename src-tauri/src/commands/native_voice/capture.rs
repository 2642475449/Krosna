//! WASAPI 共享模式。COM 对象在独立采集线程创建和释放，取消时关闭接收端即可退出。
use std::{thread, time::Duration};
use tokio::sync::mpsc;
use windows::Win32::{
    Foundation::E_ACCESSDENIED,
    Media::Audio::*,
    System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    },
};

pub const SAMPLE_RATE: u32 = 16_000;
pub const BYTES_PER_SECOND: usize = SAMPLE_RATE as usize * 2;
pub const MAX_BYTES: usize = BYTES_PER_SECOND * 60;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Failure {
    Permission,
    NoDevice,
    Unavailable,
}

pub enum Packet {
    Ready,
    Audio(Vec<u8>),
    Error(Failure),
}

fn format() -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: SAMPLE_RATE,
        nAvgBytesPerSec: BYTES_PER_SECOND as u32,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    }
}

fn failure(error: windows::core::Error) -> Failure {
    if error.code() == E_ACCESSDENIED {
        Failure::Permission
    } else {
        Failure::Unavailable
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

pub fn start() -> Result<mpsc::Receiver<Packet>, Failure> {
    // 最多缓存约一秒的系统音频包。服务退出或长时间不消费时关停设备。
    let (sender, receiver) = mpsc::channel(100);
    thread::Builder::new()
        .name("voice-capture".into())
        .spawn(move || {
            if let Err(reason) = run(&sender) {
                let _ = sender.try_send(Packet::Error(reason));
            }
        })
        .map_err(|_| Failure::Unavailable)?;
    Ok(receiver)
}

fn run(sender: &mpsc::Sender<Packet>) -> Result<(), Failure> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }.map_err(failure)?;
    let _apartment = Apartment;
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(failure)?;
    let device =
        unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) }.map_err(|e| {
            if e.code() == E_ACCESSDENIED {
                Failure::Permission
            } else {
                Failure::NoDevice
            }
        })?;
    let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(failure)?;
    // 由系统将设备原始声道和采样率转换到识别服务要求的 16 kHz 单声道 PCM。
    unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            1_000_000,
            0,
            &format(),
            None,
        )
    }
    .map_err(failure)?;
    let capture: IAudioCaptureClient = unsafe { client.GetService() }.map_err(failure)?;
    if sender.is_closed() {
        return Ok(());
    }
    unsafe { client.Start() }.map_err(failure)?;
    let result = pump(sender, &capture);
    let _ = unsafe { client.Stop() };
    result
}

fn pump(sender: &mpsc::Sender<Packet>, capture: &IAudioCaptureClient) -> Result<(), Failure> {
    sender
        .try_send(Packet::Ready)
        .map_err(|_| Failure::Unavailable)?;
    while !sender.is_closed() {
        if unsafe { capture.GetNextPacketSize() }.map_err(failure)? == 0 {
            thread::sleep(Duration::from_millis(8));
            continue;
        }
        let mut data = std::ptr::null_mut();
        let mut frames = 0;
        let mut flags = 0;
        unsafe { capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None) }
            .map_err(failure)?;
        // GetBuffer 仅在匹配的 ReleaseBuffer 之前提供有效数据，静音包可以没有数据指针。
        let bytes = if frames > SAMPLE_RATE {
            None
        } else if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
            Some(vec![0; frames as usize * 2])
        } else if !data.is_null() {
            Some(unsafe { std::slice::from_raw_parts(data, frames as usize * 2) }.to_vec())
        } else {
            None
        };
        unsafe { capture.ReleaseBuffer(frames) }.map_err(failure)?;
        if frames > 0 {
            sender
                .try_send(Packet::Audio(bytes.ok_or(Failure::Unavailable)?))
                .map_err(|_| Failure::Unavailable)?;
        }
    }
    Ok(())
}

pub fn level(pcm: &[u8]) -> f32 {
    let energy: f32 = pcm
        .chunks_exact(2)
        .map(|bytes| {
            let sample = i16::from_le_bytes([bytes[0], bytes[1]]) as f32 / 32768.;
            sample * sample
        })
        .sum();
    (energy / (pcm.len() / 2).max(1) as f32).sqrt().min(1.)
}

pub fn wav(pcm: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pcm.len() + 44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(pcm.len() as u32 + 36).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(BYTES_PER_SECOND as u32).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_packets_and_wav_use_the_same_pcm_format() {
        let samples = [0, 64, 0, 192];
        assert_eq!(level(&samples), 0.5);
        assert_eq!(level(&[0; 320]), 0.);
        assert_eq!(level(&[]), 0.);
        let encoded = wav(&samples);
        assert_eq!(&encoded[0..4], b"RIFF");
        assert_eq!(&encoded[4..8], &40u32.to_le_bytes());
        assert_eq!(&encoded[8..16], b"WAVEfmt ");
        assert_eq!(&encoded[24..28], &format().nSamplesPerSec.to_le_bytes());
        assert_eq!(&encoded[28..32], &format().nAvgBytesPerSec.to_le_bytes());
        assert_eq!(&encoded[40..44], &4u32.to_le_bytes());
        assert_eq!(&encoded[44..], &samples);
        assert_eq!(wav(&vec![0; MAX_BYTES]).len(), 1_920_044);
    }
}
