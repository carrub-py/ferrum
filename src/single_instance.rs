use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(target_os = "windows")]
use std::os::windows::fs::OpenOptionsExt;

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use serde::{Deserialize, Serialize};
use tao::event_loop::EventLoopProxy;

use crate::browser::BrowserEvent;

const MAX_IPC_LINE_BYTES: u64 = 32 * 1024;
const MAX_FORWARDED_URLS: usize = 16;

#[derive(Debug, Serialize, Deserialize)]
struct InstanceLock {
    port: u16,
    token: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct HandOffPayload {
    token: String,
    urls: Vec<String>,
}

pub struct SingleInstanceGuard {
    lock_path: PathBuf,
    _os_lock_file: Option<File>,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.lock_path);
    }
}

fn lock_file_path_for(profile_dir: &Path) -> PathBuf {
    let _ = fs::create_dir_all(profile_dir);
    profile_dir.join("instance.lock.json")
}

fn os_kernel_lock_path_for(profile_dir: &Path) -> PathBuf {
    let _ = fs::create_dir_all(profile_dir);
    profile_dir.join(".instance.oslock")
}

fn try_acquire_os_lock(profile_dir: &Path) -> Option<File> {
    let path = os_kernel_lock_path_for(profile_dir);
    let mut opts = OpenOptions::new();
    opts.create(true).read(true).write(true).truncate(false);
    #[cfg(target_os = "windows")]
    {
        // share_mode(0) grants exclusive kernel handle ownership; automatically released on crash/kill!
        opts.share_mode(0);
    }
    opts.open(path).ok()
}

/// Returns `true` if another OS process currently holds the active kernel lock for `profile_dir`.
pub fn is_profile_locked(profile_dir: &Path) -> bool {
    let path = profile_dir.join(".instance.oslock");
    if !path.exists() {
        return false;
    }
    try_acquire_os_lock(profile_dir).is_none()
}

/// If another Ferrum window for the given profile is already running, forwards `urls` to it and returns `true`.
pub fn try_forward_to_running_instance_for(profile_dir: &Path, urls: &[String]) -> bool {
    // Fast-fail if no active process holds the kernel lock (eliminates stale-port startup stalls after crashes!)
    if !is_profile_locked(profile_dir) {
        return false;
    }
    let lock_path = lock_file_path_for(profile_dir);
    let Ok(raw) = fs::read_to_string(&lock_path) else {
        return false;
    };
    let Ok(lock) = serde_json::from_str::<InstanceLock>(&raw) else {
        return false;
    };

    let addr = format!("127.0.0.1:{}", lock.port);
    let Ok(sock_addr) = addr.parse() else {
        return false;
    };
    let Ok(mut stream) = TcpStream::connect_timeout(&sock_addr, Duration::from_millis(150)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));

    let capped_urls: Vec<String> = urls.iter().take(MAX_FORWARDED_URLS).cloned().collect();
    let payload = HandOffPayload {
        token: lock.token,
        urls: capped_urls,
    };
    let Ok(mut line) = serde_json::to_string(&payload) else {
        return false;
    };
    line.push('\n');

    if stream.write_all(line.as_bytes()).is_err() {
        return false;
    }

    let mut reader = BufReader::new((&stream).take(256));
    let mut reply = String::new();
    matches!(reader.read_line(&mut reply), Ok(n) if n > 0 && reply.trim() == "OK")
}

/// Starts the localhost single-instance listener for a specific profile directory,
/// authenticated with a random 192-bit session token and backed by a kernel file lock.
pub fn start_listener_for(
    profile_dir: &Path,
    proxy: EventLoopProxy<BrowserEvent>,
) -> Option<SingleInstanceGuard> {
    let os_lock = try_acquire_os_lock(profile_dir);
    let listener = TcpListener::bind("127.0.0.1:0").ok()?;
    let port = listener.local_addr().ok()?.port();

    let mut token_bytes = [0u8; 24];
    let _ = getrandom::fill(&mut token_bytes);
    let token = B64.encode(token_bytes);

    let lock_path = lock_file_path_for(profile_dir);
    let lock = InstanceLock {
        port,
        token: token.clone(),
    };
    if let Ok(json) = serde_json::to_string(&lock) {
        let _ = fs::write(&lock_path, json);
    }

    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let proxy_conn = proxy.clone();
            let expected_tok = token.clone();
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(350)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(350)));

                let mut reader = BufReader::new((&stream).take(MAX_IPC_LINE_BYTES));
                let mut line = String::new();
                if reader.read_line(&mut line).is_ok()
                    && let Ok(mut payload) = serde_json::from_str::<HandOffPayload>(line.trim())
                    && constant_time_eq(payload.token.as_bytes(), expected_tok.as_bytes())
                {
                    payload.urls.truncate(MAX_FORWARDED_URLS);
                    let _ = proxy_conn.send_event(BrowserEvent::ExternalOpenUrls(payload.urls));
                    let mut writer = stream;
                    let _ = writer.write_all(b"OK\n");
                }
            });
        }
    });

    Some(SingleInstanceGuard {
        lock_path,
        _os_lock_file: os_lock,
    })
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}
