use rustfft::{num_complex::Complex, FftPlanner};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const BANDS: usize = 48;
const FFT_SIZE: usize = 1024;

static LATEST_BANDS: OnceLock<Mutex<[f32; BANDS]>> = OnceLock::new();
static RUNNING: AtomicBool = AtomicBool::new(false);
static LAST_POLL_MS: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn store_bands() -> &'static Mutex<[f32; BANDS]> {
    LATEST_BANDS.get_or_init(|| Mutex::new([0.0; BANDS]))
}

#[tauri::command]
pub fn spectrum_bands() -> Vec<f32> {
    LAST_POLL_MS.store(now_ms(), Ordering::Relaxed);
    if !RUNNING.swap(true, Ordering::SeqCst) {
        std::thread::spawn(capture_loop);
    }
    store_bands()
        .lock()
        .map(|arr| arr.to_vec())
        .unwrap_or_else(|_| vec![0.0; BANDS])
}

#[tauri::command]
pub fn spectrum_stop() {
    if crate::keyboard_rgb::is_rhythm_active() {
        return;
    }
    LAST_POLL_MS.store(0, Ordering::Relaxed);
    if let Ok(mut guard) = store_bands().lock() {
        *guard = [0.0; BANDS];
    }
}

#[cfg(target_os = "windows")]
mod wasapi_win {
    use super::*;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C, packed)]
    struct WaveFormatEx {
        w_format_tag: u16,
        n_channels: u16,
        n_samples_per_sec: u32,
        n_avg_bytes_per_sec: u32,
        n_block_align: u16,
        w_bits_per_sample: u16,
        cb_size: u16,
    }

    #[repr(C, packed)]
    struct WaveFormatExtensible {
        format: WaveFormatEx,
        samples: u16,
        dw_channel_mask: u32,
        sub_format: Guid,
    }

    const _: () = assert!(std::mem::size_of::<WaveFormatEx>() == 18);
    const _: () = assert!(std::mem::size_of::<WaveFormatExtensible>() == 40);

    const CLSID_MMDEVICE_ENUMERATOR: Guid = Guid {
        data1: 0xBCDE0395,
        data2: 0xE52F,
        data3: 0x467C,
        data4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
    };
    const IID_IMMDEVICE_ENUMERATOR: Guid = Guid {
        data1: 0xA95664D2,
        data2: 0x9614,
        data3: 0x4F35,
        data4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
    };
    const IID_IAUDIO_CLIENT: Guid = Guid {
        data1: 0x1CB9AD4C,
        data2: 0xDBFA,
        data3: 0x4C32,
        data4: [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2],
    };
    const IID_IAUDIO_CAPTURE_CLIENT: Guid = Guid {
        data1: 0xC8ADBD64,
        data2: 0xE71E,
        data3: 0x48A0,
        data4: [0xA4, 0xDE, 0x18, 0x5C, 0x39, 0x5C, 0xD3, 0x17],
    };
    const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: Guid = Guid {
        data1: 0x00000003,
        data2: 0x0000,
        data3: 0x0010,
        data4: [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
    };

    const COINIT_MULTITHREADED: u32 = 0x0;
    const CLSCTX_ALL: u32 = 0x17;
    const AUDCLNT_SHAREMODE_SHARED: u32 = 0;
    const AUDCLNT_STREAMFLAGS_LOOPBACK: u32 = 0x00020000;
    const AUDCLNT_BUFFERFLAGS_SILENT: u32 = 0x2;

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
        fn CoUninitialize();
        fn CoCreateInstance(
            rclsid: *const Guid,
            p_unk_outer: *mut c_void,
            dw_cls_context: u32,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> i32;
        fn CoTaskMemFree(pv: *mut c_void);
    }

    #[inline]
    unsafe fn vtable_fn<T>(obj: *mut c_void, idx: usize) -> T {
        unsafe {
            let vtbl = *(obj as *const *const usize);
            std::mem::transmute_copy(&*vtbl.add(idx))
        }
    }

    unsafe fn release(obj: *mut c_void) {
        if !obj.is_null() {
            unsafe {
                let rel: unsafe extern "system" fn(*mut c_void) -> u32 = vtable_fn(obj, 2);
                rel(obj);
            }
        }
    }

    fn guid_eq(a: &Guid, b: &Guid) -> bool {
        a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
    }

    pub fn run_capture() {
        unsafe {
            let hr_init = CoInitializeEx(std::ptr::null_mut(), COINIT_MULTITHREADED);
            let need_uninit = hr_init >= 0;

            let mut enumerator: *mut c_void = std::ptr::null_mut();
            let hr = CoCreateInstance(
                &CLSID_MMDEVICE_ENUMERATOR,
                std::ptr::null_mut(),
                CLSCTX_ALL,
                &IID_IMMDEVICE_ENUMERATOR,
                &mut enumerator,
            );
            if hr < 0 || enumerator.is_null() {
                if need_uninit {
                    CoUninitialize();
                }
                return;
            }

            // IMMDeviceEnumerator::GetDefaultAudioEndpoint (vtable index 4): prefer eMultimedia (1), fallback eConsole (0)
            let get_default: unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> i32 =
                vtable_fn(enumerator, 4);
            let mut device: *mut c_void = std::ptr::null_mut();
            let mut hr = get_default(enumerator, 0 /* eRender */, 1 /* eMultimedia */, &mut device);
            if hr < 0 || device.is_null() {
                hr = get_default(enumerator, 0 /* eRender */, 0 /* eConsole */, &mut device);
            }
            if hr < 0 || device.is_null() {
                release(enumerator);
                if need_uninit {
                    CoUninitialize();
                }
                return;
            }

            // IMMDevice::Activate (vtable index 3)
            let activate: unsafe extern "system" fn(
                *mut c_void,
                *const Guid,
                u32,
                *mut c_void,
                *mut *mut c_void,
            ) -> i32 = vtable_fn(device, 3);
            let mut audio_client: *mut c_void = std::ptr::null_mut();
            let hr = activate(
                device,
                &IID_IAUDIO_CLIENT,
                CLSCTX_ALL,
                std::ptr::null_mut(),
                &mut audio_client,
            );
            if hr < 0 || audio_client.is_null() {
                release(device);
                release(enumerator);
                if need_uninit {
                    CoUninitialize();
                }
                return;
            }

            // IAudioClient::GetMixFormat (vtable index 8)
            let get_mix_format: unsafe extern "system" fn(*mut c_void, *mut *mut WaveFormatEx) -> i32 =
                vtable_fn(audio_client, 8);
            let mut fmt_ptr: *mut WaveFormatEx = std::ptr::null_mut();
            let hr = get_mix_format(audio_client, &mut fmt_ptr);
            if hr < 0 || fmt_ptr.is_null() {
                release(audio_client);
                release(device);
                release(enumerator);
                if need_uninit {
                    CoUninitialize();
                }
                return;
            }

            let fmt_tag = std::ptr::addr_of!((*fmt_ptr).w_format_tag).read_unaligned();
            let channels = (std::ptr::addr_of!((*fmt_ptr).n_channels).read_unaligned() as usize).max(1);
            let sample_rate = std::ptr::addr_of!((*fmt_ptr).n_samples_per_sec).read_unaligned().max(8000) as f32;
            let bits = std::ptr::addr_of!((*fmt_ptr).w_bits_per_sample).read_unaligned();
            let cb_size = std::ptr::addr_of!((*fmt_ptr).cb_size).read_unaligned();
            let is_float = fmt_tag == 3
                || (fmt_tag == 0xFFFE
                    && cb_size >= 22
                    && guid_eq(
                        &std::ptr::addr_of!((*(fmt_ptr as *const WaveFormatExtensible)).sub_format).read_unaligned(),
                        &KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
                    ));

            // IAudioClient::Initialize (vtable index 3)
            let initialize: unsafe extern "system" fn(
                *mut c_void,
                u32,
                u32,
                i64,
                i64,
                *const WaveFormatEx,
                *const Guid,
            ) -> i32 = vtable_fn(audio_client, 3);
            // 100ms buffer in 100-ns units
            let hr = initialize(
                audio_client,
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                1_000_000,
                0,
                fmt_ptr,
                std::ptr::null(),
            );
            CoTaskMemFree(fmt_ptr as *mut c_void);
            if hr < 0 {
                release(audio_client);
                release(device);
                release(enumerator);
                if need_uninit {
                    CoUninitialize();
                }
                return;
            }

            // IAudioClient::GetService (vtable index 14)
            let get_service: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
                vtable_fn(audio_client, 14);
            let mut capture_client: *mut c_void = std::ptr::null_mut();
            let hr = get_service(audio_client, &IID_IAUDIO_CAPTURE_CLIENT, &mut capture_client);
            if hr < 0 || capture_client.is_null() {
                release(audio_client);
                release(device);
                release(enumerator);
                if need_uninit {
                    CoUninitialize();
                }
                return;
            }

            // IAudioClient::Start (vtable index 10), Stop (vtable index 11)
            let start_fn: unsafe extern "system" fn(*mut c_void) -> i32 = vtable_fn(audio_client, 10);
            let stop_fn: unsafe extern "system" fn(*mut c_void) -> i32 = vtable_fn(audio_client, 11);
            if start_fn(audio_client) < 0 {
                release(capture_client);
                release(audio_client);
                release(device);
                release(enumerator);
                if need_uninit {
                    CoUninitialize();
                }
                return;
            }

            // IAudioCaptureClient: GetBuffer (3), ReleaseBuffer (4), GetNextPacketSize (5)
            let get_next_pkt: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 =
                vtable_fn(capture_client, 5);
            let get_buffer: unsafe extern "system" fn(
                *mut c_void,
                *mut *const u8,
                *mut u32,
                *mut u32,
                *mut u64,
                *mut u64,
            ) -> i32 = vtable_fn(capture_client, 3);
            let release_buffer: unsafe extern "system" fn(*mut c_void, u32) -> i32 =
                vtable_fn(capture_client, 4);

            let mut planner = FftPlanner::<f32>::new();
            let fft = planner.plan_fft_forward(FFT_SIZE);
            let hann: Vec<f32> = (0..FFT_SIZE)
                .map(|i| {
                    0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / (FFT_SIZE - 1) as f32).cos())
                })
                .collect();
            let mut ring = [0.0f32; FFT_SIZE];
            let mut ring_pos = 0usize;
            let mut fft_buf = vec![Complex::new(0.0f32, 0.0f32); FFT_SIZE];
            let mut smooth = [0.0f32; BANDS];

            // Precompute logarithmic frequency edges (35 Hz -> 14 kHz)
            let min_freq = 35.0f32;
            let max_freq = (sample_rate * 0.45).min(14_500.0);
            let mut band_bins = [(1usize, 2usize); BANDS];
            let bin_hz = sample_rate / FFT_SIZE as f32;
            for b in 0..BANDS {
                let t0 = b as f32 / BANDS as f32;
                let t1 = (b + 1) as f32 / BANDS as f32;
                let f0 = min_freq * (max_freq / min_freq).powf(t0);
                let f1 = min_freq * (max_freq / min_freq).powf(t1);
                let lo = ((f0 / bin_hz).floor() as usize).clamp(1, FFT_SIZE / 2 - 2);
                let hi = ((f1 / bin_hz).ceil() as usize).clamp(lo + 1, FFT_SIZE / 2 - 1);
                band_bins[b] = (lo, hi);
            }

            loop {
                let last = LAST_POLL_MS.load(Ordering::Relaxed);
                if last == 0 || now_ms().saturating_sub(last) > 2500 {
                    break;
                }

                let mut got_audio = false;
                loop {
                    let mut pkt_frames = 0u32;
                    if get_next_pkt(capture_client, &mut pkt_frames) < 0 || pkt_frames == 0 {
                        break;
                    }
                    let mut data_ptr: *const u8 = std::ptr::null();
                    let mut num_frames = 0u32;
                    let mut flags = 0u32;
                    if get_buffer(
                        capture_client,
                        &mut data_ptr,
                        &mut num_frames,
                        &mut flags,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                    ) < 0
                    {
                        break;
                    }
                    let n = num_frames as usize;
                    if (flags & AUDCLNT_BUFFERFLAGS_SILENT) != 0 || data_ptr.is_null() {
                        for _ in 0..n {
                            ring[ring_pos] = 0.0;
                            ring_pos = (ring_pos + 1) % FFT_SIZE;
                        }
                    } else if is_float && bits == 32 {
                        let slice = std::slice::from_raw_parts(data_ptr as *const f32, n * channels);
                        for frame in slice.chunks_exact(channels) {
                            let mut sum = 0.0f32;
                            for &s in frame {
                                sum += s;
                            }
                            ring[ring_pos] = sum / channels as f32;
                            ring_pos = (ring_pos + 1) % FFT_SIZE;
                        }
                        got_audio = true;
                    } else if !is_float && bits == 16 {
                        let slice = std::slice::from_raw_parts(data_ptr as *const i16, n * channels);
                        for frame in slice.chunks_exact(channels) {
                            let mut sum = 0.0f32;
                            for &s in frame {
                                sum += s as f32 / 32768.0;
                            }
                            ring[ring_pos] = sum / channels as f32;
                            ring_pos = (ring_pos + 1) % FFT_SIZE;
                        }
                        got_audio = true;
                    }
                    let _ = release_buffer(capture_client, num_frames);
                }

                if got_audio {
                    for i in 0..FFT_SIZE {
                        let s = ring[(ring_pos + i) % FFT_SIZE];
                        fft_buf[i] = Complex::new(s * hann[i], 0.0);
                    }
                    fft.process(&mut fft_buf);
                    let inv_n = 2.0 / FFT_SIZE as f32;
                    for b in 0..BANDS {
                        let (lo, hi) = band_bins[b];
                        let mut peak = 0.0f32;
                        let mut avg = 0.0f32;
                        for k in lo..hi {
                            let mag = fft_buf[k].norm() * inv_n;
                            if mag > peak {
                                peak = mag;
                            }
                            avg += mag;
                        }
                        avg /= (hi - lo).max(1) as f32;
                        let energy = peak * 0.65 + avg * 0.35;
                        // Perceptual treble boost so high frequencies remain vivid
                        let tilt = 1.0 + (b as f32 / BANDS as f32) * 1.9;
                        let db = 20.0 * (energy * tilt).max(1e-6).log10();
                        let norm = ((db + 54.0) / 44.0).clamp(0.0, 1.0).powf(1.15);
                        let alpha = if norm > smooth[b] { 0.58 } else { 0.22 };
                        smooth[b] += (norm - smooth[b]) * alpha;
                    }
                } else {
                    for v in &mut smooth {
                        *v *= 0.84;
                        if *v < 0.004 {
                            *v = 0.0;
                        }
                    }
                }

                if let Ok(mut guard) = store_bands().lock() {
                    *guard = smooth;
                }
                std::thread::sleep(Duration::from_millis(16));
            }

            let _ = stop_fn(audio_client);
            release(capture_client);
            release(audio_client);
            release(device);
            release(enumerator);
            if need_uninit {
                CoUninitialize();
            }
        }
    }
}

fn capture_loop() {
    #[cfg(target_os = "windows")]
    wasapi_win::run_capture();
    if let Ok(mut guard) = store_bands().lock() {
        *guard = [0.0; BANDS];
    }
    RUNNING.store(false, Ordering::SeqCst);
}
