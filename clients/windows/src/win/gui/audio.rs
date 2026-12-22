//! Windows audio I/O for Freefall: 24 kHz mono 16-bit LE PCM microphone
//! capture (40 ms chunks + RMS level) and streaming 24 kHz mono 16-bit LE
//! playback (`VoicePlayer`) using WinMM (`CALLBACK_EVENT`, never calling
//! WinMM from a callback thread).

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::{
    CALLBACK_EVENT, HWAVEIN, HWAVEOUT, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, WAVEINCAPSW, WHDR_DONE,
    waveInAddBuffer, waveInClose, waveInGetDevCapsW, waveInGetNumDevs, waveInOpen, waveInPrepareHeader, waveInReset,
    waveInStart, waveInStop, waveInUnprepareHeader, waveOutClose, waveOutOpen, waveOutPrepareHeader, waveOutReset,
    waveOutUnprepareHeader, waveOutWrite,
};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

pub const SAMPLE_RATE: u32 = 24_000;
/// 40 ms of 24 kHz mono 16-bit PCM = 960 samples = 1,920 bytes.
pub const CHUNK_BYTES: usize = 1_920;
const RING_BUFFERS: usize = 8;

fn pcm_format() -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: SAMPLE_RATE,
        nAvgBytesPerSec: SAMPLE_RATE * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    }
}

/// List available microphone device names on Windows.
pub fn list_microphones() -> Vec<String> {
    let mut out = Vec::new();
    // SAFETY: WinMM query on integer indices 0..count.
    unsafe {
        let count = waveInGetNumDevs();
        for i in 0..count {
            let mut caps = WAVEINCAPSW::default();
            if waveInGetDevCapsW(i as usize, &mut caps, size_of::<WAVEINCAPSW>() as u32) == 0 {
                let pname = caps.szPname;
                let end = pname.iter().position(|&c| c == 0).unwrap_or(pname.len());
                let name = String::from_utf16_lossy(&pname[..end]).trim().to_string();
                if !name.is_empty() {
                    out.push(name);
                }
            }
        }
    }
    out
}

fn device_id_for(preferred: &str) -> u32 {
    let want = preferred.trim();
    if want.is_empty() {
        return WAVE_MAPPER;
    }
    // SAFETY: WinMM query on integer indices 0..count so returned index matches WinMM device ID.
    unsafe {
        let count = waveInGetNumDevs();
        for i in 0..count {
            let mut caps = WAVEINCAPSW::default();
            if waveInGetDevCapsW(i as usize, &mut caps, size_of::<WAVEINCAPSW>() as u32) == 0 {
                let pname = caps.szPname;
                let end = pname.iter().position(|&c| c == 0).unwrap_or(pname.len());
                let name = String::from_utf16_lossy(&pname[..end]).trim().to_string();
                if name.eq_ignore_ascii_case(want) {
                    return i;
                }
            }
        }
    }
    WAVE_MAPPER
}

/// Compute normalized 0.0..=1.0 audio level from PCM16LE samples (dBFS curve).
pub fn rms_level(pcm: &[u8]) -> f32 {
    let samples = pcm.len() / 2;
    if samples == 0 {
        return 0.0;
    }
    let mut sum_sq = 0.0_f64;
    for pair in pcm.chunks_exact(2) {
        let s = i16::from_le_bytes([pair[0], pair[1]]) as f64 / 32768.0;
        sum_sq += s * s;
    }
    let rms = (sum_sq / samples as f64).sqrt();
    if rms <= 1e-6 {
        return 0.0;
    }
    let db = 20.0 * rms.log10();
    ((db + 50.0) / 44.0).clamp(0.0, 1.0) as f32
}

/// Live microphone capture streaming 24 kHz mono PCM16LE chunks.
pub struct MicCapture {
    stop: Arc<AtomicBool>,
    event: isize,
    thread: Option<JoinHandle<()>>,
}

impl MicCapture {
    pub fn start(preferred_device: &str, mut on_chunk: Box<dyn FnMut(Vec<u8>, f32) + Send>) -> Result<Self, String> {
        let dev_id = if super::system::is_fake() {
            0
        } else {
            device_id_for(preferred_device)
        };
        // SAFETY: manual-reset=false auto-reset event owned until thread exits.
        let event = unsafe { CreateEventW(None, false, false, None) }.map_err(|e| format!("mic event: {e}"))?;
        let ev_raw = event.0 as isize;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();

        if super::system::is_fake() {
            let thread = thread::spawn(move || {
                while !stop_bg.load(Ordering::Acquire) {
                    on_chunk(vec![0; 640], 0.0);
                    thread::sleep(std::time::Duration::from_millis(20));
                }
            });
            return Ok(Self {
                stop,
                event: ev_raw,
                thread: Some(thread),
            });
        }
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let thread = thread::spawn(move || {
            let ev = HANDLE(ev_raw as *mut core::ffi::c_void);
            let fmt = pcm_format();
            let mut hwi = HWAVEIN::default();
            // SAFETY: WinMM capture lifecycle lives entirely on this thread.
            let open_res =
                unsafe { waveInOpen(Some(&mut hwi), dev_id, &fmt, Some(ev.0 as usize), None, CALLBACK_EVENT) };
            if open_res != 0 {
                let _ = ready_tx.send(Err(format!("microphone unavailable (WinMM error {open_res})")));
                return;
            }

            let mut bufs: Vec<Vec<u8>> = (0..RING_BUFFERS).map(|_| vec![0u8; CHUNK_BYTES]).collect();
            let mut hdrs: Vec<WAVEHDR> = bufs
                .iter_mut()
                .map(|b| WAVEHDR {
                    lpData: windows::core::PSTR(b.as_mut_ptr()),
                    dwBufferLength: b.len() as u32,
                    ..Default::default()
                })
                .collect();

            let mut start_err = None;
            unsafe {
                for hdr in &mut hdrs {
                    let pr = waveInPrepareHeader(hwi, hdr, size_of::<WAVEHDR>() as u32);
                    if pr != 0 {
                        start_err = Some(format!("microphone buffer prepare failed (WinMM error {pr})"));
                        break;
                    }
                    let ar = waveInAddBuffer(hwi, hdr, size_of::<WAVEHDR>() as u32);
                    if ar != 0 {
                        start_err = Some(format!("microphone queue failed (WinMM error {ar})"));
                        break;
                    }
                }
                if start_err.is_none() {
                    let sr = waveInStart(hwi);
                    if sr != 0 {
                        start_err = Some(format!("microphone start failed (WinMM error {sr})"));
                    }
                }
            }
            if let Some(err) = start_err {
                unsafe {
                    let _ = waveInReset(hwi);
                    for hdr in &mut hdrs {
                        let _ = waveInUnprepareHeader(hwi, hdr, size_of::<WAVEHDR>() as u32);
                    }
                    let _ = waveInClose(hwi);
                }
                let _ = ready_tx.send(Err(err));
                return;
            }
            let _ = ready_tx.send(Ok(()));

            while !stop_bg.load(Ordering::Relaxed) {
                unsafe {
                    WaitForSingleObject(ev, 60);
                }
                for (i, hdr) in hdrs.iter_mut().enumerate() {
                    if (hdr.dwFlags & WHDR_DONE) != 0 {
                        let got = (hdr.dwBytesRecorded as usize).min(bufs[i].len());
                        if got >= 2 && !stop_bg.load(Ordering::Relaxed) {
                            let even = got - (got % 2);
                            let chunk = bufs[i][..even].to_vec();
                            let level = rms_level(&chunk);
                            on_chunk(chunk, level);
                        }
                        if !stop_bg.load(Ordering::Relaxed) {
                            hdr.dwBytesRecorded = 0;
                            unsafe {
                                let _ = waveInAddBuffer(hwi, hdr, size_of::<WAVEHDR>() as u32);
                            }
                        }
                    }
                }
            }

            unsafe {
                let _ = waveInStop(hwi);
                let _ = waveInReset(hwi);
                for hdr in &mut hdrs {
                    let _ = waveInUnprepareHeader(hwi, hdr, size_of::<WAVEHDR>() as u32);
                }
                let _ = waveInClose(hwi);
            }
        });

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                stop,
                event: ev_raw,
                thread: Some(thread),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                unsafe {
                    let _ = CloseHandle(HANDLE(ev_raw as *mut core::ffi::c_void));
                }
                Err(e)
            }
            Err(_) => {
                let _ = thread.join();
                unsafe {
                    let _ = CloseHandle(HANDLE(ev_raw as *mut core::ffi::c_void));
                }
                Err("microphone failed to start".into())
            }
        }
    }

    fn stop_inner(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            // SAFETY: event handle is owned by MicCapture and closed only after thread joins.
            let h = HANDLE(self.event as *mut core::ffi::c_void);
            unsafe {
                let _ = SetEvent(h);
            }
            let _ = t.join();
            unsafe {
                let _ = CloseHandle(h);
            }
            self.event = 0;
        }
    }
}

impl Drop for MicCapture {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

enum PlayerMsg {
    Play(Vec<u8>),
    Flush,
    Shutdown,
}

/// Streaming 24 kHz mono PCM16LE audio player (Live `voice.out` and OpenAI TTS).
#[derive(Clone)]
pub struct VoicePlayer {
    tx: Sender<PlayerMsg>,
}

struct ActiveBuffer {
    _data: Box<[u8]>,
    hdr: Box<WAVEHDR>,
}

impl VoicePlayer {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<PlayerMsg>();
        thread::spawn(move || {
            let mut hwo: Option<HWAVEOUT> = None;
            let mut active: VecDeque<ActiveBuffer> = VecDeque::new();

            let open_device = |hwo: &mut Option<HWAVEOUT>| {
                if hwo.is_some() {
                    return true;
                }
                let fmt = pcm_format();
                let mut handle = HWAVEOUT::default();
                // SAFETY: open default wave output device.
                let res = unsafe {
                    waveOutOpen(
                        Some(&mut handle),
                        WAVE_MAPPER,
                        &fmt,
                        None,
                        None,
                        windows::Win32::Media::Audio::MIDI_WAVE_OPEN_TYPE(0),
                    )
                };
                if res == 0 {
                    *hwo = Some(handle);
                    true
                } else {
                    false
                }
            };

            let reclaim = |hwo: HWAVEOUT, active: &mut VecDeque<ActiveBuffer>| {
                while let Some(front) = active.front() {
                    if (front.hdr.dwFlags & WHDR_DONE) == 0 {
                        break;
                    }
                    let mut done = active.pop_front().unwrap();
                    unsafe {
                        let _ = waveOutUnprepareHeader(hwo, &mut *done.hdr, size_of::<WAVEHDR>() as u32);
                    }
                }
            };

            let flush_all = |hwo: &mut Option<HWAVEOUT>, active: &mut VecDeque<ActiveBuffer>| {
                if let Some(handle) = *hwo {
                    unsafe {
                        let _ = waveOutReset(handle);
                        while let Some(mut buf) = active.pop_front() {
                            let _ = waveOutUnprepareHeader(handle, &mut *buf.hdr, size_of::<WAVEHDR>() as u32);
                        }
                    }
                }
            };

            let mut idle_ticks = 0u32;
            loop {
                let msg = match rx.recv_timeout(std::time::Duration::from_millis(40)) {
                    Ok(m) => m,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if let Some(handle) = hwo {
                            reclaim(handle, &mut active);
                            if active.is_empty() {
                                idle_ticks = idle_ticks.saturating_add(1);
                                // Release the output device after ~5 seconds of silence.
                                if idle_ticks >= 125
                                    && let Some(h) = hwo.take()
                                {
                                    unsafe {
                                        let _ = waveOutClose(h);
                                    }
                                    idle_ticks = 0;
                                }
                            } else {
                                idle_ticks = 0;
                            }
                        }
                        continue;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                };
                match msg {
                    PlayerMsg::Play(pcm) => {
                        if pcm.len() < 2 {
                            continue;
                        }
                        idle_ticks = 0;
                        let even = pcm.len() - (pcm.len() % 2);
                        if !open_device(&mut hwo) {
                            continue;
                        }
                        let handle = hwo.unwrap();
                        reclaim(handle, &mut active);
                        if active.len() >= 256 {
                            // Guard against unbounded memory if the audio endpoint stalls.
                            flush_all(&mut hwo, &mut active);
                        }
                        let Some(handle) = hwo else { continue };
                        let mut data = pcm[..even].to_vec().into_boxed_slice();
                        let mut hdr = Box::new(WAVEHDR {
                            lpData: windows::core::PSTR(data.as_mut_ptr()),
                            dwBufferLength: data.len() as u32,
                            ..Default::default()
                        });
                        let mut write_failed = false;
                        unsafe {
                            if waveOutPrepareHeader(handle, &mut *hdr, size_of::<WAVEHDR>() as u32) == 0 {
                                if waveOutWrite(handle, &mut *hdr, size_of::<WAVEHDR>() as u32) == 0 {
                                    active.push_back(ActiveBuffer { _data: data, hdr });
                                } else {
                                    let _ = waveOutUnprepareHeader(handle, &mut *hdr, size_of::<WAVEHDR>() as u32);
                                    write_failed = true;
                                }
                            } else {
                                write_failed = true;
                            }
                        }
                        if write_failed {
                            // Endpoint disconnected or invalidated (e.g. headset unplugged):
                            // close and let the next chunk reopen the current default device.
                            flush_all(&mut hwo, &mut active);
                            if let Some(h) = hwo.take() {
                                unsafe {
                                    let _ = waveOutClose(h);
                                }
                            }
                        }
                    }
                    PlayerMsg::Flush => {
                        flush_all(&mut hwo, &mut active);
                    }
                    PlayerMsg::Shutdown => {
                        flush_all(&mut hwo, &mut active);
                        if let Some(handle) = hwo.take() {
                            unsafe {
                                let _ = waveOutClose(handle);
                            }
                        }
                        break;
                    }
                }
            }
            flush_all(&mut hwo, &mut active);
            if let Some(handle) = hwo.take() {
                unsafe {
                    let _ = waveOutClose(handle);
                }
            }
        });
        Self { tx }
    }

    pub fn play(&self, pcm: Vec<u8>) {
        let _ = self.tx.send(PlayerMsg::Play(pcm));
    }

    pub fn flush(&self) {
        let _ = self.tx.send(PlayerMsg::Flush);
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(PlayerMsg::Shutdown);
    }
}
