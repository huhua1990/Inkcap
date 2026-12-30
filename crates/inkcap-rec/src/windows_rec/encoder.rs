use std::path::Path;

use inkcap_core::RecordingCodec;
use windows::core::HSTRING;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFSample, IMFSinkWriter, IMFMediaBuffer, IMFMediaType,
    MFCreateAttributes, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
    MFCreateSinkWriterFromURL, MFAudioFormat_AAC, MFAudioFormat_PCM, MFMediaType_Audio,
    MFMediaType_Video, MFVideoFormat_H264, MFVideoFormat_HEVC, MFVideoFormat_RGB32,
    MF_MT_ALL_SAMPLES_INDEPENDENT, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
    MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
    MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
    MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MAX_KEYFRAME_SPACING, MF_MT_PIXEL_ASPECT_RATIO,
    MF_MT_SUBTYPE, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SINK_WRITER_DISABLE_THROTTLING,
    MFVideoInterlace_Progressive,
};

pub const AUDIO_SAMPLE_RATE: u32 = 48_000;
pub const AUDIO_CHANNELS: u32 = 2;

pub struct MfEncoder {
    writer: IMFSinkWriter,
    video_stream: u32,
    audio_stream: Option<u32>,
    out_w: u32,
    out_h: u32,
    fps: u32,
    is_hevc: bool,
    started: bool,
    first_video_ts: Option<i64>,
    last_video_ts: i64,
    first_audio_ts: Option<i64>,
}

// Safety: Protected behind Mutex in SharedRecState orchestration; COM MTA is active.
unsafe impl Send for MfEncoder {}

impl MfEncoder {
    /// Create a hardware-accelerated MediaFoundation SinkWriter.
    /// When `codec == Hevc`, attempts HEVC first and silently falls back to H.264 if no HEVC MFT is installed.
    pub fn create(
        out_path: &Path,
        out_w: u32,
        out_h: u32,
        fps: u32,
        codec: RecordingCodec,
        target_bitrate: u32,
        enable_audio: bool,
    ) -> Result<Self, String> {
        if codec == RecordingCodec::Hevc {
            if let Ok(enc) = Self::try_create(out_path, out_w, out_h, fps, true, target_bitrate, enable_audio) {
                return Ok(enc);
            }
            let h264_bps = ((target_bitrate as f64) * 1.65).clamp(450_000.0, 14_000_000.0) as u32;
            Self::try_create(out_path, out_w, out_h, fps, false, h264_bps, enable_audio)
        } else {
            Self::try_create(out_path, out_w, out_h, fps, false, target_bitrate, enable_audio)
        }
    }

    fn try_create(
        out_path: &Path,
        out_w: u32,
        out_h: u32,
        fps: u32,
        use_hevc: bool,
        bitrate: u32,
        enable_audio: bool,
    ) -> Result<Self, String> {
        unsafe {
            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 3).map_err(|e| format!("MFCreateAttributes: {e}"))?;
            let attrs = attrs.ok_or_else(|| "null IMFAttributes".to_string())?;
            let _ = attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);
            let _ = attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1);

            let url = HSTRING::from(out_path.to_string_lossy().as_ref());
            let writer: IMFSinkWriter = MFCreateSinkWriterFromURL(&url, None, &attrs)
                .map_err(|e| format!("MFCreateSinkWriterFromURL: {e}"))?;

            // Output video media type (HEVC or H.264)
            let out_vid: IMFMediaType =
                MFCreateMediaType().map_err(|e| format!("MFCreateMediaType: {e}"))?;
            out_vid.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok();
            out_vid
                .SetGUID(
                    &MF_MT_SUBTYPE,
                    if use_hevc {
                        &MFVideoFormat_HEVC
                    } else {
                        &MFVideoFormat_H264
                    },
                )
                .ok();
            out_vid.SetUINT32(&MF_MT_AVG_BITRATE, bitrate).ok();
            out_vid
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .ok();
            out_vid
                .SetUINT64(&MF_MT_FRAME_SIZE, pack_u32_pair(out_w, out_h))
                .ok();
            out_vid
                .SetUINT64(&MF_MT_FRAME_RATE, pack_u32_pair(fps.max(12), 1))
                .ok();
            out_vid
                .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u32_pair(1, 1))
                .ok();
            // Long GOP (2s) keeps static desktop recordings compact
            let _ = out_vid.SetUINT32(&MF_MT_MAX_KEYFRAME_SPACING, fps.max(12) * 2);

            let video_stream = writer
                .AddStream(&out_vid)
                .map_err(|e| format!("AddStream(video): {e}"))?;

            // Input video media type: top-down BGRA32 (positive stride)
            let in_vid: IMFMediaType =
                MFCreateMediaType().map_err(|e| format!("MFCreateMediaType(in): {e}"))?;
            in_vid.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok();
            in_vid.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).ok();
            in_vid
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .ok();
            in_vid
                .SetUINT64(&MF_MT_FRAME_SIZE, pack_u32_pair(out_w, out_h))
                .ok();
            in_vid
                .SetUINT64(&MF_MT_FRAME_RATE, pack_u32_pair(fps.max(12), 1))
                .ok();
            in_vid
                .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u32_pair(1, 1))
                .ok();
            in_vid.SetUINT32(&MF_MT_DEFAULT_STRIDE, out_w * 4).ok();
            in_vid.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1).ok();

            writer
                .SetInputMediaType(video_stream, &in_vid, None)
                .map_err(|e| format!("SetInputMediaType(video): {e}"))?;

            // Optional AAC audio stream (64kbps, 48kHz, stereo)
            let audio_stream = if enable_audio {
                let try_audio = (|| -> Option<u32> {
                    let out_aud = MFCreateMediaType().ok()?;
                    out_aud.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).ok()?;
                    out_aud.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC).ok()?;
                    out_aud
                        .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AUDIO_SAMPLE_RATE)
                        .ok()?;
                    out_aud
                        .SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, AUDIO_CHANNELS)
                        .ok()?;
                    out_aud.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).ok()?;
                    out_aud
                        .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 8_000)
                        .ok()?;
                    let sid = writer.AddStream(&out_aud).ok()?;

                    let in_aud = MFCreateMediaType().ok()?;
                    in_aud.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).ok()?;
                    in_aud.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).ok()?;
                    in_aud
                        .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AUDIO_SAMPLE_RATE)
                        .ok()?;
                    in_aud
                        .SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, AUDIO_CHANNELS)
                        .ok()?;
                    in_aud.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).ok()?;
                    let block_align = AUDIO_CHANNELS * 2;
                    in_aud
                        .SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, block_align)
                        .ok()?;
                    in_aud
                        .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, AUDIO_SAMPLE_RATE * block_align)
                        .ok()?;
                    writer.SetInputMediaType(sid, &in_aud, None).ok()?;
                    Some(sid)
                })();
                try_audio
            } else {
                None
            };

            writer
                .BeginWriting()
                .map_err(|e| format!("BeginWriting: {e}"))?;

            Ok(Self {
                writer,
                video_stream,
                audio_stream,
                out_w,
                out_h,
                fps: fps.max(12),
                is_hevc: use_hevc,
                started: true,
                first_video_ts: None,
                last_video_ts: -1,
                first_audio_ts: None,
            })
        }
    }

    pub fn is_hevc(&self) -> bool {
        self.is_hevc
    }

    /// Actual encoded video timeline duration in seconds (relative to first written frame).
    pub fn recorded_duration_sec(&self) -> f64 {
        if self.last_video_ts < 0 {
            return 0.0;
        }
        let frame_dur = (10_000_000i64 / self.fps as i64).max(166_666);
        (self.last_video_ts + frame_dur) as f64 / 10_000_000.0
    }

    pub fn write_video_bgra(&mut self, bgra: &[u8], ts_100ns: i64) -> Result<(), String> {
        if !self.started {
            return Ok(());
        }
        let expected = (self.out_w as usize) * (self.out_h as usize) * 4;
        if bgra.len() < expected {
            return Err("video frame buffer too small".into());
        }

        let base = *self.first_video_ts.get_or_insert(ts_100ns);
        let mut rel_ts = (ts_100ns - base).max(0);
        if rel_ts <= self.last_video_ts {
            rel_ts = self.last_video_ts + 1;
        }
        let duration = (10_000_000i64 / self.fps as i64).max(166_666);
        self.last_video_ts = rel_ts;

        unsafe {
            let buffer: IMFMediaBuffer = MFCreateMemoryBuffer(expected as u32)
                .map_err(|e| format!("MFCreateMemoryBuffer: {e}"))?;
            let mut ptr = std::ptr::null_mut();
            buffer
                .Lock(&mut ptr, None, None)
                .map_err(|e| format!("buffer.Lock: {e}"))?;
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), ptr, expected);
            let _ = buffer.Unlock();
            let _ = buffer.SetCurrentLength(expected as u32);

            let sample: IMFSample = MFCreateSample().map_err(|e| format!("MFCreateSample: {e}"))?;
            sample.AddBuffer(&buffer).ok();
            sample.SetSampleTime(rel_ts).ok();
            sample.SetSampleDuration(duration).ok();

            self.writer
                .WriteSample(self.video_stream, &sample)
                .map_err(|e| format!("WriteSample(video): {e}"))
        }
    }

    pub fn write_audio_pcm_i16(&mut self, samples_i16: &[i16], ts_100ns: i64) -> Result<(), String> {
        if !self.started || samples_i16.is_empty() {
            return Ok(());
        }
        let Some(sid) = self.audio_stream else {
            return Ok(());
        };
        let byte_len = samples_i16.len() * 2;
        let frames = samples_i16.len() as i64 / AUDIO_CHANNELS as i64;
        let dur_100ns = (frames * 10_000_000) / AUDIO_SAMPLE_RATE as i64;
        let base = *self.first_audio_ts.get_or_insert(ts_100ns);
        let rel_ts = (ts_100ns - base).max(0);

        unsafe {
            let buffer: IMFMediaBuffer = MFCreateMemoryBuffer(byte_len as u32)
                .map_err(|e| format!("MFCreateMemoryBuffer(aud): {e}"))?;
            let mut ptr = std::ptr::null_mut();
            buffer
                .Lock(&mut ptr, None, None)
                .map_err(|e| format!("aud buffer.Lock: {e}"))?;
            std::ptr::copy_nonoverlapping(samples_i16.as_ptr() as *const u8, ptr, byte_len);
            let _ = buffer.Unlock();
            let _ = buffer.SetCurrentLength(byte_len as u32);

            let sample: IMFSample = MFCreateSample().map_err(|e| format!("MFCreateSample(aud): {e}"))?;
            sample.AddBuffer(&buffer).ok();
            sample.SetSampleTime(rel_ts).ok();
            sample.SetSampleDuration(dur_100ns.max(1)).ok();

            self.writer
                .WriteSample(sid, &sample)
                .map_err(|e| format!("WriteSample(audio): {e}"))
        }
    }

    pub fn finalize(&mut self) -> Result<(), String> {
        if !self.started {
            return Ok(());
        }
        self.started = false;
        unsafe {
            self.writer
                .Finalize()
                .map_err(|e| format!("SinkWriter::Finalize: {e}"))
        }
    }
}

#[inline]
pub fn pack_u32_pair(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | (lo as u64)
}

#[allow(dead_code)]
pub fn _keep_d3d_import(_: &ID3D11Device) {}
