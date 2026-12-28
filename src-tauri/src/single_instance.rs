use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    ptr::null,
    time::Duration,
};
use tauri::AppHandle;
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE},
    System::Threading::CreateMutexW,
};

const MUTEX_NAME: &str = "Local\\YTMDeskNext_SingleInstance_v1";

pub(crate) struct InstanceGuard {
    handle: HANDLE,
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(port_file_path());
        if !self.handle.is_null() {
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }
}

fn port_file_path() -> PathBuf {
    std::env::temp_dir().join("ytm-desk-next.instance")
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn notify_existing_instance() -> bool {
    let Ok(raw) = fs::read_to_string(port_file_path()) else {
        return false;
    };
    let Ok(port) = raw.trim().parse::<u16>() else {
        return false;
    };
    let addr = format!("127.0.0.1:{port}");
    let Ok(addr) = addr.parse() else {
        return false;
    };
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(450)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(450)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(450)));
    if stream.write_all(b"SHOW\n").is_err() {
        return false;
    }
    let _ = stream.flush();
    let mut ack = [0u8; 8];
    let _ = stream.read(&mut ack);
    true
}

/// Acquires the Windows per-user single-instance mutex.
/// Returns `None` if another instance is already running (after waking it up).
pub(crate) fn acquire_or_focus() -> Option<InstanceGuard> {
    let wide = to_wide(MUTEX_NAME);
    let handle = unsafe { CreateMutexW(null(), 0, wide.as_ptr()) };
    if handle.is_null() {
        // If mutex creation unexpectedly fails, allow launch rather than blocking the user.
        return Some(InstanceGuard { handle });
    }
    let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already_exists {
        if !notify_existing_instance() {
            std::thread::sleep(Duration::from_millis(180));
            let _ = notify_existing_instance();
        }
        unsafe {
            CloseHandle(handle);
        }
        return None;
    }
    Some(InstanceGuard { handle })
}

pub(crate) fn spawn_wake_listener(app: AppHandle) {
    let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
        return;
    };
    let Ok(local_addr) = listener.local_addr() else {
        return;
    };
    let _ = fs::write(port_file_path(), local_addr.port().to_string());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
            let mut buf = [0u8; 32];
            let n = stream.read(&mut buf).unwrap_or(0);
            let msg = std::str::from_utf8(&buf[..n]).unwrap_or("");
            if msg.trim() == "SHOW" {
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || {
                    crate::desktop_settings::show_window(&handle);
                });
                let _ = stream.write_all(b"OK\n");
                let _ = stream.flush();
            }
        }
    });
}
