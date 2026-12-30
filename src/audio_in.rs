#![allow(clippy::upper_case_acronyms)]

use std::collections::VecDeque;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

pub const SAMPLE_RATE: u32 = 16_000;
const CHANNELS: u16 = 1;
const BITS_PER_SAMPLE: u16 = 16;
const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_MAPPER: u32 = u32::MAX;
const CALLBACK_EVENT: u32 = 0x0005_0000;
const WHDR_DONE: u32 = 0x0000_0001;
const MMSYSERR_NOERROR: u32 = 0;
const NUM_BUFFERS: usize = 6;
const BUFFER_SAMPLES: usize = 1600; // 100ms at 16kHz
const WAVEFORM_BARS: usize = 48;

#[repr(C, packed(1))]
#[derive(Clone, Copy)]
struct WAVEFORMATEX {
    w_format_tag: u16,
    n_channels: u16,
    n_samples_per_sec: u32,
    n_avg_bytes_per_sec: u32,
    n_block_align: u16,
    w_bits_per_sample: u16,
    cb_size: u16,
}

#[repr(C)]
struct WAVEHDR {
    lp_data: *mut u8,
    dw_buffer_length: u32,
    dw_bytes_recorded: u32,
    dw_user: usize,
    dw_flags: u32,
    dw_loops: u32,
    lp_next: *mut WAVEHDR,
    reserved: usize,
}

#[repr(C)]
struct WAVEINCAPSW {
    w_mid: u16,
    w_pid: u16,
    v_driver_version: u32,
    sz_pname: [u16; 32],
    dw_formats: u32,
    w_channels: u16,
    w_reserved1: u16,
}

#[link(name = "winmm")]
extern "system" {
    fn waveInGetNumDevs() -> u32;
    fn waveInGetDevCapsW(u_device_id: usize, pwic: *mut WAVEINCAPSW, cbwic: u32) -> u32;
    fn waveInOpen(
        phwi: *mut *mut c_void,
        u_device_id: u32,
        pwfx: *const WAVEFORMATEX,
        dw_callback: usize,
        dw_instance: usize,
        fdw_open: u32,
    ) -> u32;
    fn waveInPrepareHeader(hwi: *mut c_void, pwh: *mut WAVEHDR, cbwh: u32) -> u32;
    fn waveInUnprepareHeader(hwi: *mut c_void, pwh: *mut WAVEHDR, cbwh: u32) -> u32;
    fn waveInAddBuffer(hwi: *mut c_void, pwh: *mut WAVEHDR, cbwh: u32) -> u32;
    fn waveInStart(hwi: *mut c_void) -> u32;
    fn waveInReset(hwi: *mut c_void) -> u32;
    fn waveInClose(hwi: *mut c_void) -> u32;
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateEventW(lp_event_attributes: *mut c_void, b_manual_reset: i32, b_initial_state: i32, lp_name: *const u16) -> *mut c_void;
    fn SetEvent(h_event: *mut c_void) -> i32;
    fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
    fn CloseHandle(h_object: *mut c_void) -> i32;
}

pub fn list_input_devices() -> Vec<(u32, String)> {
    let count = unsafe { waveInGetNumDevs() };
    let mut out = Vec::new();
    for id in 0..count {
        let mut caps = WAVEINCAPSW {
            w_mid: 0,
            w_pid: 0,
            v_driver_version: 0,
            sz_pname: [0; 32],
            dw_formats: 0,
            w_channels: 0,
            w_reserved1: 0,
        };
        let res = unsafe {
            waveInGetDevCapsW(id as usize, &mut caps, std::mem::size_of::<WAVEINCAPSW>() as u32)
        };
        if res == MMSYSERR_NOERROR {
            let end = caps.sz_pname.iter().position(|&c| c == 0).unwrap_or(caps.sz_pname.len());
            let name = String::from_utf16_lossy(&caps.sz_pname[..end]).trim().to_string();
            out.push((id, name));
        }
    }
    out
}

fn resolve_device_id(mic_device: Option<&str>) -> u32 {
    let Some(needle) = mic_device.map(|s| s.trim()).filter(|s| !s.is_empty()) else {
        return WAVE_MAPPER;
    };
    let needle_low = needle.to_ascii_lowercase();
    for (id, name) in list_input_devices() {
        if name.eq_ignore_ascii_case(needle) || name.to_ascii_lowercase().contains(&needle_low) {
            return id;
        }
    }
    WAVE_MAPPER
}

struct ActiveCapture {
    stop_flag: Arc<AtomicBool>,
    event_handle: usize,
    join_handle: JoinHandle<Vec<f32>>,
}

pub struct AudioRecorder {
    active: Option<ActiveCapture>,
    pub live_rms: Arc<AtomicU32>,
    pub waveform: Arc<Mutex<VecDeque<f32>>>,
}

impl AudioRecorder {
    pub fn new() -> Self {
        Self {
            active: None,
            live_rms: Arc::new(AtomicU32::new(0.0f32.to_bits())),
            waveform: Arc::new(Mutex::new(VecDeque::from(vec![0.0; WAVEFORM_BARS]))),
        }
    }

    pub fn is_recording(&self) -> bool {
        self.active.is_some()
    }

    #[allow(dead_code)]
    pub fn current_rms(&self) -> f32 {
        f32::from_bits(self.live_rms.load(Ordering::Relaxed))
    }

    #[allow(dead_code)]
    pub fn waveform_snapshot(&self) -> Vec<f32> {
        self.waveform
            .lock()
            .map(|q| q.iter().copied().collect())
            .unwrap_or_else(|_| vec![0.0; WAVEFORM_BARS])
    }

    pub fn start(&mut self, mic_device: Option<&str>) -> Result<(), String> {
        if self.active.is_some() {
            return Ok(());
        }

        let dev_id = resolve_device_id(mic_device);
        let fmt = WAVEFORMATEX {
            w_format_tag: WAVE_FORMAT_PCM,
            n_channels: CHANNELS,
            n_samples_per_sec: SAMPLE_RATE,
            n_avg_bytes_per_sec: SAMPLE_RATE * (CHANNELS as u32) * (BITS_PER_SAMPLE as u32 / 8),
            n_block_align: CHANNELS * (BITS_PER_SAMPLE / 8),
            w_bits_per_sample: BITS_PER_SAMPLE,
            cb_size: 0,
        };

        let event = unsafe { CreateEventW(ptr::null_mut(), 0, 0, ptr::null()) };
        if event.is_null() {
            return Err("CreateEventW failed for audio capture".to_string());
        }

        let mut hwi: *mut c_void = ptr::null_mut();
        let rc = unsafe {
            waveInOpen(
                &mut hwi,
                dev_id,
                &fmt,
                event as usize,
                0,
                CALLBACK_EVENT,
            )
        };
        if rc != MMSYSERR_NOERROR || hwi.is_null() {
            unsafe { CloseHandle(event) };
            return Err(format!("waveInOpen failed (device={dev_id}, code={rc})"));
        }

        if let Ok(mut wf) = self.waveform.lock() {
            wf.clear();
            wf.extend(std::iter::repeat(0.0).take(WAVEFORM_BARS));
        }
        self.live_rms.store(0.0f32.to_bits(), Ordering::Relaxed);

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop_flag);
        let rms_bg = Arc::clone(&self.live_rms);
        let wf_bg = Arc::clone(&self.waveform);
        let hwi_addr = hwi as usize;
        let event_addr = event as usize;

        let join_handle = thread::Builder::new()
            .name("WinmmAudioCapture".into())
            .spawn(move || {
                let hwi = hwi_addr as *mut c_void;
                let event = event_addr as *mut c_void;
                let buf_bytes = BUFFER_SAMPLES * 2;
                let mut raw_bufs: Vec<Vec<u8>> = (0..NUM_BUFFERS).map(|_| vec![0u8; buf_bytes]).collect();
                let mut headers: Vec<Box<WAVEHDR>> = raw_bufs
                    .iter_mut()
                    .map(|b| {
                        Box::new(WAVEHDR {
                            lp_data: b.as_mut_ptr(),
                            dw_buffer_length: buf_bytes as u32,
                            dw_bytes_recorded: 0,
                            dw_user: 0,
                            dw_flags: 0,
                            dw_loops: 0,
                            lp_next: ptr::null_mut(),
                            reserved: 0,
                        })
                    })
                    .collect();

                let hdr_size = std::mem::size_of::<WAVEHDR>() as u32;
                unsafe {
                    for hdr in headers.iter_mut() {
                        waveInPrepareHeader(hwi, hdr.as_mut(), hdr_size);
                        waveInAddBuffer(hwi, hdr.as_mut(), hdr_size);
                    }
                    waveInStart(hwi);
                }

                let mut samples: Vec<f32> = Vec::with_capacity(SAMPLE_RATE as usize * 8);

                let drain = |headers: &mut Vec<Box<WAVEHDR>>, requeue: bool, samples: &mut Vec<f32>| {
                    for hdr in headers.iter_mut() {
                        if (hdr.dw_flags & WHDR_DONE) != 0 {
                            let bytes = hdr.dw_bytes_recorded as usize;
                            let n = bytes / 2;
                            if n > 0 && !hdr.lp_data.is_null() {
                                let slice = unsafe { std::slice::from_raw_parts(hdr.lp_data, bytes) };
                                let mut sum_sq = 0.0f64;
                                for chunk in slice.chunks_exact(2) {
                                    let s = i16::from_le_bytes([chunk[0], chunk[1]]);
                                    let f = (s as f32) / 32768.0;
                                    sum_sq += (f as f64) * (f as f64);
                                    samples.push(f);
                                }
                                let rms = (sum_sq / (n as f64)).sqrt() as f32;
                                rms_bg.store(rms.to_bits(), Ordering::Relaxed);
                                if let Ok(mut wf) = wf_bg.lock() {
                                    if wf.len() >= WAVEFORM_BARS {
                                        wf.pop_front();
                                    }
                                    wf.push_back((rms * 6.5).clamp(0.0, 1.0));
                                }
                            }
                            if requeue {
                                hdr.dw_bytes_recorded = 0;
                                hdr.dw_flags &= !WHDR_DONE;
                                unsafe {
                                    waveInAddBuffer(hwi, hdr.as_mut(), hdr_size);
                                }
                            }
                        }
                    }
                };

                while !stop_bg.load(Ordering::Relaxed) {
                    unsafe { WaitForSingleObject(event, 100) };
                    drain(&mut headers, !stop_bg.load(Ordering::Relaxed), &mut samples);
                }

                unsafe {
                    waveInReset(hwi);
                }
                drain(&mut headers, false, &mut samples);
                unsafe {
                    for hdr in headers.iter_mut() {
                        waveInUnprepareHeader(hwi, hdr.as_mut(), hdr_size);
                    }
                    waveInClose(hwi);
                    CloseHandle(event);
                }
                rms_bg.store(0.0f32.to_bits(), Ordering::Relaxed);
                samples
            })
            .map_err(|e| {
                unsafe {
                    waveInClose(hwi);
                    CloseHandle(event);
                }
                format!("failed to spawn audio capture thread: {e}")
            })?;

        self.active = Some(ActiveCapture {
            stop_flag,
            event_handle: event_addr,
            join_handle,
        });
        Ok(())
    }

    pub fn stop(&mut self) -> (Vec<f32>, f32, f32) {
        let Some(active) = self.active.take() else {
            return (Vec::new(), 0.0, 0.0);
        };
        active.stop_flag.store(true, Ordering::Relaxed);
        unsafe { SetEvent(active.event_handle as *mut c_void) };
        let samples = active.join_handle.join().unwrap_or_default();
        self.live_rms.store(0.0f32.to_bits(), Ordering::Relaxed);
        if samples.is_empty() {
            return (samples, 0.0, 0.0);
        }
        let duration = samples.len() as f32 / SAMPLE_RATE as f32;
        let sum_sq: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
        let rms = (sum_sq / samples.len() as f64).sqrt() as f32;
        (samples, duration, rms)
    }
}

impl Drop for AudioRecorder {
    fn drop(&mut self) {
        if self.active.is_some() {
            let _ = self.stop();
        }
    }
}

/// Trim leading and trailing silence using 20ms RMS windows, keeping 150ms padding.
pub fn trim_silence(samples: &[f32], sample_rate: u32, rms_threshold: f32) -> Vec<f32> {
    if samples.is_empty() || sample_rate == 0 {
        return Vec::new();
    }
    let win = (sample_rate as usize / 50).max(1); // 20ms
    let pad = (sample_rate as usize * 15) / 100; // 150ms
    let thr = rms_threshold.max(0.002);

    let mut first_active: Option<usize> = None;
    let mut last_active: Option<usize> = None;

    let mut offset = 0usize;
    while offset < samples.len() {
        let end = (offset + win).min(samples.len());
        let slice = &samples[offset..end];
        let sum_sq: f64 = slice.iter().map(|&s| (s as f64) * (s as f64)).sum();
        let rms = (sum_sq / slice.len() as f64).sqrt() as f32;
        if rms >= thr {
            if first_active.is_none() {
                first_active = Some(offset);
            }
            last_active = Some(end);
        }
        offset = end;
    }

    match (first_active, last_active) {
        (Some(s), Some(e)) => {
            let start = s.saturating_sub(pad);
            let end = (e + pad).min(samples.len());
            samples[start..end].to_vec()
        }
        _ => samples.to_vec(),
    }
}

/// Load a standard RIFF/WAVE file (16-bit PCM or 32-bit IEEE float), downmix to mono,
/// and linearly resample to 16 kHz.
pub fn load_wav_mono_16k(path: &std::path::Path) -> Result<(Vec<f32>, f32), String> {
    let data = std::fs::read(path).map_err(|e| format!("failed to read WAV {}: {e}", path.display()))?;
    if data.len() < 44 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err("invalid WAV header (expected RIFF/WAVE)".to_string());
    }

    let mut pos = 12usize;
    let mut audio_format: u16 = 0;
    let mut num_channels: u16 = 0;
    let mut src_rate: u32 = 0;
    let mut bits_per_sample: u16 = 0;
    let mut pcm_bytes: Option<&[u8]> = None;

    while pos + 8 <= data.len() {
        let id = &data[pos..pos + 4];
        let size = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]]) as usize;
        pos += 8;
        let end = pos.saturating_add(size).min(data.len());
        if id == b"fmt " && end - pos >= 16 {
            audio_format = u16::from_le_bytes([data[pos], data[pos + 1]]);
            num_channels = u16::from_le_bytes([data[pos + 2], data[pos + 3]]);
            src_rate = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]]);
            bits_per_sample = u16::from_le_bytes([data[pos + 14], data[pos + 15]]);
        } else if id == b"data" {
            pcm_bytes = Some(&data[pos..end]);
        }
        pos = end + (size & 1);
    }

    let raw = pcm_bytes.ok_or_else(|| "WAV missing data chunk".to_string())?;
    if num_channels == 0 || src_rate == 0 {
        return Err("invalid WAV fmt chunk (channels or sample rate is 0)".to_string());
    }

    let ch = num_channels as usize;
    let mono: Vec<f32> = match (audio_format, bits_per_sample) {
        (1, 16) => {
            let frame_bytes = ch * 2;
            raw.chunks_exact(frame_bytes)
                .map(|frame| {
                    let mut sum = 0.0f32;
                    for c in 0..ch {
                        let s = i16::from_le_bytes([frame[c * 2], frame[c * 2 + 1]]);
                        sum += s as f32 / 32768.0;
                    }
                    sum / ch as f32
                })
                .collect()
        }
        (3, 32) => {
            let frame_bytes = ch * 4;
            raw.chunks_exact(frame_bytes)
                .map(|frame| {
                    let mut sum = 0.0f32;
                    for c in 0..ch {
                        let f = f32::from_le_bytes([
                            frame[c * 4],
                            frame[c * 4 + 1],
                            frame[c * 4 + 2],
                            frame[c * 4 + 3],
                        ]);
                        sum += if f.is_finite() { f } else { 0.0 };
                    }
                    sum / ch as f32
                })
                .collect()
        }
        _ => {
            return Err(format!(
                "unsupported WAV format (format={audio_format}, bits={bits_per_sample}); expected 16-bit PCM or 32-bit float"
            ));
        }
    };

    if mono.is_empty() {
        return Err("WAV contains no audio samples".to_string());
    }

    let resampled = if src_rate == SAMPLE_RATE {
        mono
    } else {
        let ratio = src_rate as f64 / SAMPLE_RATE as f64;
        let out_len = ((mono.len() as f64) / ratio).round().max(1.0) as usize;
        let mut out = Vec::with_capacity(out_len);
        for i in 0..out_len {
            let src_pos = i as f64 * ratio;
            let idx = src_pos.floor() as usize;
            let frac = (src_pos - idx as f64) as f32;
            let a = mono[idx.min(mono.len() - 1)];
            let b = mono[(idx + 1).min(mono.len() - 1)];
            out.push(a + (b - a) * frac);
        }
        out
    };
    let dur = resampled.len() as f32 / SAMPLE_RATE as f32;
    Ok((resampled, dur))
}
