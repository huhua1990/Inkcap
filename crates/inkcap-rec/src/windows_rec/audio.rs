use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX,
};
const WAVE_FORMAT_IEEE_FLOAT: u16 = 0x0003;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};

use crate::windows_rec::encoder::{MfEncoder, AUDIO_CHANNELS, AUDIO_SAMPLE_RATE};
use crate::windows_rec::SharedRecState;

pub struct WasapiAudioHandle {
    threads: Vec<JoinHandle<()>>,
}

impl WasapiAudioHandle {
    pub fn stop(self) {
        for t in self.threads {
            let _ = t.join();
        }
    }
}

pub fn start_wasapi_audio(
    capture_sys: bool,
    capture_mic: bool,
    state: Arc<SharedRecState>,
    encoder: Arc<Mutex<MfEncoder>>,
) -> WasapiAudioHandle {
    let mut threads = Vec::new();
    let mix_lock = Arc::new(Mutex::new(()));

    if capture_sys {
        let st = state.clone();
        let enc = encoder.clone();
        let ml = mix_lock.clone();
        threads.push(thread::spawn(move || {
            run_capture_loop(true, st, enc, ml);
        }));
    }
    if capture_mic {
        let st = state.clone();
        let enc = encoder.clone();
        let ml = mix_lock;
        threads.push(thread::spawn(move || {
            run_capture_loop(false, st, enc, ml);
        }));
    }

    WasapiAudioHandle { threads }
}

fn run_capture_loop(
    is_loopback: bool,
    state: Arc<SharedRecState>,
    encoder: Arc<Mutex<MfEncoder>>,
    _mix_lock: Arc<Mutex<()>>,
) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let res = (|| -> Result<(), ()> {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|_| ())?;
            let device = enumerator
                .GetDefaultAudioEndpoint(
                    if is_loopback { eRender } else { eCapture },
                    eConsole,
                )
                .map_err(|_| ())?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(|_| ())?;
            let fmt_ptr: *mut WAVEFORMATEX = client.GetMixFormat().map_err(|_| ())?;
            let fmt = &*fmt_ptr;
            let src_rate = fmt.nSamplesPerSec.max(8_000);
            let src_ch = fmt.nChannels.max(1) as usize;
            let src_bits = fmt.wBitsPerSample;
            let is_float = fmt.wFormatTag == WAVE_FORMAT_IEEE_FLOAT as u16
                || (fmt.wFormatTag == 0xFFFE && src_bits == 32);

            let stream_flags = if is_loopback {
                AUDCLNT_STREAMFLAGS_LOOPBACK
            } else {
                0
            };
            // 100ms buffer in 100ns units
            let init_res = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                stream_flags,
                1_000_000,
                0,
                fmt_ptr,
                None,
            );
            if init_res.is_err() {
                CoTaskMemFree(Some(fmt_ptr as *const _));
                return Err(());
            }
            let cap_client: IAudioCaptureClient = client.GetService().map_err(|_| {
                CoTaskMemFree(Some(fmt_ptr as *const _));
            })?;
            client.Start().map_err(|_| {
                CoTaskMemFree(Some(fmt_ptr as *const _));
            })?;

            let mut out_pcm: Vec<i16> = Vec::with_capacity(4096);
            while !state.stop_requested.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(12));
                if state.paused.load(Ordering::Relaxed) {
                    // Drain buffer while paused so audio doesn't burst on resume.
                    while cap_client.GetNextPacketSize().unwrap_or(0) > 0 {
                        let mut data_ptr = std::ptr::null_mut();
                        let mut num_frames = 0u32;
                        let mut flags = 0u32;
                        if cap_client
                            .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                            .is_ok()
                        {
                            let _ = cap_client.ReleaseBuffer(num_frames);
                        } else {
                            break;
                        }
                    }
                    continue;
                }

                let enabled = if is_loopback {
                    state.sys_audio.load(Ordering::Relaxed)
                } else {
                    state.mic.load(Ordering::Relaxed)
                };

                while cap_client.GetNextPacketSize().unwrap_or(0) > 0 {
                    let mut data_ptr = std::ptr::null_mut();
                    let mut num_frames = 0u32;
                    let mut flags = 0u32;
                    if cap_client
                        .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                        .is_err()
                    {
                        break;
                    }
                    if enabled && num_frames > 0 && !data_ptr.is_null() {
                        let silent = (flags & 2) != 0; // AUDCLNT_BUFFERFLAGS_SILENT
                        convert_to_stereo_48k_i16(
                            data_ptr,
                            num_frames as usize,
                            src_rate,
                            src_ch,
                            src_bits,
                            is_float,
                            silent,
                            &mut out_pcm,
                        );
                        if !out_pcm.is_empty() {
                            let ts = state.media_time_100ns();
                            if let Ok(mut enc) = encoder.lock() {
                                let _ = enc.write_audio_pcm_i16(&out_pcm, ts);
                            }
                        }
                    }
                    let _ = cap_client.ReleaseBuffer(num_frames);
                }
            }

            let _ = client.Stop();
            CoTaskMemFree(Some(fmt_ptr as *const _));
            Ok(())
        })();
        let _ = res;
        CoUninitialize();
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn convert_to_stereo_48k_i16(
    data_ptr: *const u8,
    frames: usize,
    src_rate: u32,
    src_ch: usize,
    src_bits: u16,
    is_float: bool,
    silent: bool,
    out: &mut Vec<i16>,
) {
    let out_frames = ((frames as u64 * AUDIO_SAMPLE_RATE as u64) / src_rate as u64).max(1) as usize;
    out.clear();
    out.reserve(out_frames * AUDIO_CHANNELS as usize);
    if silent {
        out.resize(out_frames * AUDIO_CHANNELS as usize, 0);
        return;
    }

    let read_sample = |f: usize, ch: usize| -> f32 {
        let idx = f * src_ch + ch.min(src_ch - 1);
        if is_float && src_bits == 32 {
            let p = data_ptr as *const f32;
            *p.add(idx)
        } else if src_bits == 16 {
            let p = data_ptr as *const i16;
            (*p.add(idx) as f32) / 32768.0
        } else {
            0.0
        }
    };

    for i in 0..out_frames {
        let sf = ((i as u64 * frames as u64) / out_frames as u64).min((frames - 1) as u64) as usize;
        let l = read_sample(sf, 0).clamp(-1.0, 1.0);
        let r = if src_ch > 1 {
            read_sample(sf, 1).clamp(-1.0, 1.0)
        } else {
            l
        };
        out.push((l * 32767.0) as i16);
        out.push((r * 32767.0) as i16);
    }
}
