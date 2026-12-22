//! Zero-C-dev-dep cross-platform 44.1 kHz mono chiptune audio output.
//! - Windows (WASAPI) & macOS (CoreAudio): uses `cpal` natively with zero external libs.
//! - Linux: runtime `dlopen("libpulse-simple.so.0")` so no `libasound2-dev`/`libpulse-dev` is required
//!   at build time, while delivering real PulseAudio/PipeWire sound on desktop Linux and graceful silence headless.

use std::collections::VecDeque;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

pub const AUDIO_SAMPLE_RATE: f32 = 44_100.0;
const MAX_RING_SAMPLES: usize = 8192;

pub struct NesAudioSink {
    ring: Arc<Mutex<VecDeque<f32>>>,
    muted: Arc<AtomicBool>,
    available: bool,
    #[cfg(any(windows, target_os = "macos"))]
    _stream: Option<cpal::Stream>,
    #[cfg(target_os = "linux")]
    _shutdown: Arc<AtomicBool>,
}

// `cpal::Stream` is `!Send` on some targets only if held across threads; we keep `NesAudioSink`
// inside the dedicated audio/emulation owner or wrap cleanly. On Linux `_shutdown` is `Send + Sync`.
#[cfg(any(windows, target_os = "macos"))]
unsafe impl Send for NesAudioSink {}
#[cfg(any(windows, target_os = "macos"))]
unsafe impl Sync for NesAudioSink {}

impl NesAudioSink {
    pub fn new() -> Self {
        let ring = Arc::new(Mutex::new(VecDeque::with_capacity(MAX_RING_SAMPLES)));
        let muted = Arc::new(AtomicBool::new(false));
        Self::init_platform(ring, muted)
    }

    pub fn is_available(&self) -> bool {
        self.available
    }

    pub fn set_muted(&self, mute: bool) {
        self.muted.store(mute, Ordering::Relaxed);
        if mute && let Ok(mut q) = self.ring.lock() {
            q.clear();
        }
    }

    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    pub fn push_samples(&self, samples: &[f32]) {
        if !self.available || samples.is_empty() || self.muted.load(Ordering::Relaxed) {
            return;
        }
        if let Ok(mut q) = self.ring.lock() {
            if q.len() + samples.len() > MAX_RING_SAMPLES {
                let drop_n = (q.len() + samples.len()).saturating_sub(MAX_RING_SAMPLES);
                let actual = drop_n.min(q.len());
                q.drain(0..actual);
            }
            q.extend(samples.iter().copied());
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    fn init_platform(ring: Arc<Mutex<VecDeque<f32>>>, muted: Arc<AtomicBool>) -> Self {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        let try_open = || -> Option<cpal::Stream> {
            let host = cpal::default_host();
            let device = host.default_output_device()?;
            let supported = device.default_output_config().ok()?;
            let channels = supported.channels() as usize;
            let config = cpal::StreamConfig {
                channels: supported.channels(),
                sample_rate: AUDIO_SAMPLE_RATE as u32,
                buffer_size: cpal::BufferSize::Default,
            };
            let ring_c = ring.clone();
            let muted_c = muted.clone();
            let stream = device
                .build_output_stream(
                    &config,
                    move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                        let is_muted = muted_c.load(Ordering::Relaxed);
                        let mut q = ring_c.lock().ok();
                        for frame in data.chunks_mut(channels.max(1)) {
                            let s = if is_muted {
                                0.0
                            } else {
                                q.as_mut().and_then(|buf| buf.pop_front()).unwrap_or(0.0) * 0.45
                            };
                            for out in frame.iter_mut() {
                                *out = s;
                            }
                        }
                    },
                    |_| {},
                    None,
                )
                .ok()?;
            stream.play().ok()?;
            Some(stream)
        };
        let stream = try_open();
        let available = stream.is_some();
        Self {
            ring,
            muted,
            available,
            _stream: stream,
        }
    }

    #[cfg(target_os = "linux")]
    fn init_platform(ring: Arc<Mutex<VecDeque<f32>>>, muted: Arc<AtomicBool>) -> Self {
        let shutdown = Arc::new(AtomicBool::new(false));
        let available = linux_pulse::spawn_pulse_writer(ring.clone(), muted.clone(), shutdown.clone());
        Self {
            ring,
            muted,
            available,
            _shutdown: shutdown,
        }
    }

    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    fn init_platform(ring: Arc<Mutex<VecDeque<f32>>>, muted: Arc<AtomicBool>) -> Self {
        Self {
            ring,
            muted,
            available: false,
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for NesAudioSink {
    fn drop(&mut self) {
        self._shutdown.store(true, Ordering::Relaxed);
    }
}

#[cfg(target_os = "linux")]
mod linux_pulse {
    use super::*;
    use std::ffi::{CStr, c_char, c_int, c_void};
    use std::ptr;
    use std::time::Duration;

    #[repr(C)]
    struct PaSampleSpec {
        format: c_int, // PA_SAMPLE_FLOAT32LE = 5
        rate: u32,
        channels: u8,
    }

    type PaSimpleNewFn = unsafe extern "C" fn(
        server: *const c_char,
        name: *const c_char,
        dir: c_int, // PA_STREAM_PLAYBACK = 1
        dev: *const c_char,
        stream_name: *const c_char,
        ss: *const PaSampleSpec,
        map: *const c_void,
        attr: *const c_void,
        error: *mut c_int,
    ) -> *mut c_void;

    type PaSimpleWriteFn = unsafe extern "C" fn(
        s: *mut c_void,
        data: *const c_void,
        bytes: usize,
        error: *mut c_int,
    ) -> c_int;

    type PaSimpleFreeFn = unsafe extern "C" fn(s: *mut c_void);

    pub fn spawn_pulse_writer(
        ring: Arc<Mutex<VecDeque<f32>>>,
        muted: Arc<AtomicBool>,
        shutdown: Arc<AtomicBool>,
    ) -> bool {
        // Quick probe: avoid opening audio in headless/CI environments without PulseAudio/PipeWire.
        let lib = unsafe {
            let name = CStr::from_bytes_with_nul_unchecked(b"libpulse-simple.so.0\0");
            libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL)
        };
        if lib.is_null() {
            return false;
        }
        let (pa_new, pa_write, pa_free) = unsafe {
            let s_new = libc::dlsym(lib, c"pa_simple_new".as_ptr());
            let s_write = libc::dlsym(lib, c"pa_simple_write".as_ptr());
            let s_free = libc::dlsym(lib, c"pa_simple_free".as_ptr());
            if s_new.is_null() || s_write.is_null() || s_free.is_null() {
                libc::dlclose(lib);
                return false;
            }
            (
                std::mem::transmute::<*mut c_void, PaSimpleNewFn>(s_new),
                std::mem::transmute::<*mut c_void, PaSimpleWriteFn>(s_write),
                std::mem::transmute::<*mut c_void, PaSimpleFreeFn>(s_free),
            )
        };

        let ss = PaSampleSpec {
            format: 5, // PA_SAMPLE_FLOAT32LE
            rate: AUDIO_SAMPLE_RATE as u32,
            channels: 1,
        };
        let mut err: c_int = 0;
        let handle = unsafe {
            pa_new(
                ptr::null(),
                c"QuickAgent NES".as_ptr(),
                1, // PA_STREAM_PLAYBACK
                ptr::null(),
                c"NES APU".as_ptr(),
                &ss,
                ptr::null(),
                ptr::null(),
                &mut err,
            )
        };
        if handle.is_null() {
            unsafe { libc::dlclose(lib) };
            return false;
        }
        let handle_addr = handle as usize;
        let lib_addr = lib as usize;

        std::thread::Builder::new()
            .name("qa-nes-audio".into())
            .spawn(move || {
                let handle = handle_addr as *mut c_void;
                let lib = lib_addr as *mut c_void;
                let mut chunk = vec![0.0f32; 512];
                while !shutdown.load(Ordering::Relaxed) {
                    let count = if muted.load(Ordering::Relaxed) {
                        0
                    } else if let Ok(mut q) = ring.lock() {
                        let n = q.len().min(chunk.len());
                        for item in chunk.iter_mut().take(n) {
                            *item = q.pop_front().unwrap_or(0.0) * 0.45;
                        }
                        n
                    } else {
                        0
                    };
                    if count == 0 {
                        std::thread::sleep(Duration::from_millis(6));
                        continue;
                    }
                    let mut werr: c_int = 0;
                    unsafe {
                        let _ = pa_write(
                            handle,
                            chunk.as_ptr() as *const c_void,
                            count * std::mem::size_of::<f32>(),
                            &mut werr,
                        );
                    }
                }
                unsafe {
                    pa_free(handle);
                    libc::dlclose(lib);
                }
            })
            .is_ok()
    }
}
