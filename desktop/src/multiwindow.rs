//! Coordination between Crow windows (one process per window) sharing a single
//! headless Chromium instance: window registry, local IPC for tab handoff,
//! drag-session broadcast, and desktop geometry/pointer queries.

use std::{
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, anyhow};
use eframe::egui::{Pos2, Rect, Vec2};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::store::data_root;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub fn from_rect(rect: Rect) -> Self {
        Self {
            x: rect.min.x,
            y: rect.min.y,
            w: rect.width(),
            h: rect.height(),
        }
    }

    pub fn contains(self, point: Pos2) -> bool {
        point.x >= self.x
            && point.y >= self.y
            && point.x <= self.x + self.w
            && point.y <= self.y + self.h
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionInfo {
    pub debugger_origin: String,
    pub chromium_pid: Option<u32>,
    pub doh_active_on_launch: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WindowEntry {
    pub pid: u32,
    pub port: u16,
    pub token: String,
    pub origin: String,
    pub window_rect: Option<RectF>,
    pub sidebar_rect: Option<RectF>,
    pub visible: bool,
    pub timestamp_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DragSession {
    pub source_pid: u32,
    pub origin: String,
    pub target_id: String,
    pub url: String,
    pub title: String,
    pub pointer: Option<[f32; 2]>,
    pub timestamp_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum IpcRequest {
    Adopt {
        token: String,
        source_pid: u32,
        origin: String,
        target_id: String,
        url: String,
        title: String,
        #[serde(default)]
        drop_y: Option<f32>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IpcResponse {
    pub ok: bool,
    pub error: Option<String>,
}

impl IpcResponse {
    pub fn ok() -> Self {
        Self {
            ok: true,
            error: None,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(message.into()),
        }
    }
}

pub struct IpcIncoming {
    pub request: IpcRequest,
    pub respond: std::sync::mpsc::Sender<IpcResponse>,
}

#[derive(Clone, Copy, Debug)]
pub struct WindowGeometry {
    pub rect: Rect,
    pub visible: bool,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn runtime_dir() -> Option<PathBuf> {
    data_root().ok().map(|root| root.join("runtime"))
}

fn windows_dir() -> Option<PathBuf> {
    runtime_dir().map(|dir| dir.join("windows"))
}

fn session_path() -> Option<PathBuf> {
    runtime_dir().map(|dir| dir.join("session.json"))
}

fn drag_path() -> Option<PathBuf> {
    runtime_dir().map(|dir| dir.join("drag.json"))
}

fn window_path(pid: u32) -> Option<PathBuf> {
    windows_dir().map(|dir| dir.join(format!("{pid}.json")))
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec(value)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

#[cfg(target_os = "linux")]
pub fn process_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

#[cfg(not(target_os = "linux"))]
pub fn process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    unsafe {
        libc::kill(pid as i32, 0) == 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Best-effort guard against signaling an unrelated process if a recorded PID
/// was reused after a crash.
pub fn is_crow_chromium(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        let Ok(cmdline) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
            return false;
        };
        let cmdline = String::from_utf8_lossy(&cmdline);
        let profile = data_root().ok().map(|root| root.join("Chromium"));
        cmdline.to_ascii_lowercase().contains("chrom")
            && profile.is_some_and(|profile| cmdline.contains(&profile.to_string_lossy().to_string()))
    }
    #[cfg(not(target_os = "linux"))]
    {
        process_alive(pid)
    }
}

pub fn load_session() -> Option<SessionInfo> {
    session_path().and_then(|path| read_json(&path))
}

pub fn save_session(info: &SessionInfo) -> Result<()> {
    let path = session_path().context("Could not resolve Crow runtime directory")?;
    write_json_atomic(&path, info)
}

pub fn remove_session() {
    if let Some(path) = session_path() {
        let _ = std::fs::remove_file(path);
    }
}

pub fn prune_windows() -> Vec<WindowEntry> {
    let Some(dir) = windows_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut live = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let Some(window) = read_json::<WindowEntry>(&path) else {
            let _ = std::fs::remove_file(&path);
            continue;
        };
        if !process_alive(window.pid) {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        live.push(window);
    }
    live
}

pub fn live_windows() -> Vec<WindowEntry> {
    prune_windows()
}

pub fn write_window(entry: &WindowEntry) {
    if let Some(path) = window_path(entry.pid) {
        let _ = write_json_atomic(&path, entry);
    }
}

pub fn remove_window(pid: u32) {
    if let Some(path) = window_path(pid) {
        let _ = std::fs::remove_file(path);
    }
}

pub fn write_drag_session(session: &DragSession) {
    if let Some(path) = drag_path() {
        let _ = write_json_atomic(&path, session);
    }
}

pub fn read_drag_session() -> Option<DragSession> {
    drag_path().and_then(|path| read_json(&path))
}

pub fn clear_drag_session(source_pid: u32) {
    let Some(path) = drag_path() else {
        return;
    };
    if let Some(existing) = read_json::<DragSession>(&path)
        && existing.source_pid != source_pid
    {
        return;
    }
    let _ = std::fs::remove_file(path);
}

/// Watches for another Crow window's active tab drag so unfocused windows can
/// wake up immediately and highlight their sidebar drop zone.
pub fn spawn_drag_watcher(
    own_pid: u32,
    external_active: std::sync::Arc<AtomicBool>,
    wake: impl Fn() + Send + 'static,
) -> std::sync::Arc<AtomicBool> {
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let thread_stop = stop.clone();
    std::thread::spawn(move || {
        let mut was_active = false;
        while !thread_stop.load(Ordering::Relaxed) {
            let active = read_drag_session().is_some_and(|session| {
                session.source_pid != own_pid
                    && now_ms().saturating_sub(session.timestamp_ms) < 900
            });
            external_active.store(active, Ordering::Relaxed);
            if active || was_active {
                wake();
            }
            was_active = active;
            for _ in 0..8 {
                if thread_stop.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(12));
            }
        }
    });
    stop
}

/// Polls Hyprland window geometry on a background thread so `hyprctl` never
/// stalls the main UI thread.
pub fn spawn_geometry_poller(
    own_pid: u32,
    fast_mode: std::sync::Arc<AtomicBool>,
    latest: std::sync::Arc<std::sync::Mutex<Option<WindowGeometry>>>,
) -> std::sync::Arc<AtomicBool> {
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let thread_stop = stop.clone();
    std::thread::spawn(move || {
        while !thread_stop.load(Ordering::Relaxed) {
            if let Some(geom) = own_window_geometry(own_pid)
                && let Ok(mut slot) = latest.lock()
            {
                *slot = Some(geom);
            }
            let sleep_steps = if fast_mode.load(Ordering::Relaxed) {
                12
            } else {
                150
            };
            for _ in 0..sleep_steps {
                if thread_stop.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    });
    stop
}

pub fn handle_conn(
    stream: TcpStream,
    expected_token: String,
    sender: tokio::sync::mpsc::UnboundedSender<IpcIncoming>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let Ok(mut reader) = stream.try_clone().map(BufReader::new) else {
        return;
    };
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let response = match serde_json::from_str::<IpcRequest>(&line) {
        Ok(request) => {
            let authorized = match &request {
                IpcRequest::Adopt { token, .. } => *token == expected_token,
            };
            if !authorized {
                IpcResponse::error("unauthorized")
            } else {
                let (respond, answer) = std::sync::mpsc::channel();
                if sender.send(IpcIncoming { request, respond }).is_err() {
                    IpcResponse::error("window is closing")
                } else {
                    answer
                        .recv_timeout(Duration::from_secs(6))
                        .unwrap_or_else(|_| IpcResponse::error("timed out moving tab"))
                }
            }
        }
        Err(error) => IpcResponse::error(format!("bad request: {error}")),
    };
    let mut writer = stream;
    if let Ok(json) = serde_json::to_string(&response) {
        let _ = writer.write_all(json.as_bytes());
        let _ = writer.write_all(b"\n");
        let _ = writer.flush();
    }
}

pub fn start_ipc_server(
    token: String,
) -> Result<(
    u16,
    tokio::sync::mpsc::UnboundedReceiver<IpcIncoming>,
)> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).context("Could not bind Crow window IPC")?;
    let port = listener.local_addr()?.port();
    let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                continue;
            };
            let token = token.clone();
            let sender = sender.clone();
            std::thread::spawn(move || handle_conn(stream, token, sender));
        }
    });
    Ok((port, receiver))
}

pub fn send_adopt(port: u16, request: &IpcRequest) -> Result<()> {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_millis(500))
        .context("target window is unavailable")?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(7)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut line = serde_json::to_string(request)?;
    line.push('\n');
    stream.write_all(line.as_bytes())?;
    stream.flush()?;
    let mut reader = BufReader::new(stream);
    let mut response_line = String::new();
    reader.read_line(&mut response_line)?;
    let response: IpcResponse = serde_json::from_str(&response_line)
        .ok()
        .ok_or_else(|| anyhow!("target window did not answer"))?;
    if response.ok {
        Ok(())
    } else {
        Err(anyhow!(
            "{}",
            response.error.unwrap_or_else(|| "tab move failed".into())
        ))
    }
}

pub fn spawn_detached_window(target_id: &str, url: &str, title: &str) -> Result<std::process::Child> {
    let executable = std::env::current_exe().context("Could not locate Crow executable")?;
    Command::new(executable)
        .args([
            "--crow-adopt-target",
            target_id,
            "--crow-adopt-url",
            url,
            "--crow-adopt-title",
            title,
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .context("Could not start a new Crow window")
}

pub fn spawn_private_window() -> Result<std::process::Child> {
    let executable = std::env::current_exe().context("Could not locate Crow executable")?;
    Command::new(executable)
        .arg("--crow-private")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .context("Could not start a private Crow window")
}

/// Starts a lightweight background poller for the global cursor position while a
/// tab is being dragged. The UI reads the latest value from the receiver.
pub fn spawn_cursor_poller() -> (
    std::sync::mpsc::Receiver<Option<Pos2>>,
    std::sync::Arc<AtomicBool>,
) {
    let (sender, receiver) = std::sync::mpsc::channel();
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let thread_stop = stop.clone();
    std::thread::spawn(move || {
        while !thread_stop.load(Ordering::Relaxed) {
            let _ = sender.send(global_cursor_position());
            for _ in 0..6 {
                if thread_stop.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    });
    (receiver, stop)
}

fn hyprland_env() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
}

fn hypr_cursor_position() -> Option<Pos2> {
    let output = Command::new("hyprctl").arg("cursorpos").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let (x, y) = text.trim().split_once(',')?;
    Some(Pos2::new(x.trim().parse().ok()?, y.trim().parse().ok()?))
}

#[cfg(target_os = "linux")]
fn x11_cursor_position() -> Option<Pos2> {
    let xlib = x11_dl::xlib::Xlib::open().ok()?;
    unsafe {
        let display = (xlib.XOpenDisplay)(std::ptr::null());
        if display.is_null() {
            return None;
        }
        let root = (xlib.XDefaultRootWindow)(display);
        let mut root_return = 0;
        let mut child_return = 0;
        let mut root_x = 0;
        let mut root_y = 0;
        let mut win_x = 0;
        let mut win_y = 0;
        let mut mask = 0;
        let ok = (xlib.XQueryPointer)(
            display,
            root,
            &mut root_return,
            &mut child_return,
            &mut root_x,
            &mut root_y,
            &mut win_x,
            &mut win_y,
            &mut mask,
        );
        (xlib.XCloseDisplay)(display);
        (ok != 0).then(|| Pos2::new(root_x as f32, root_y as f32))
    }
}

#[cfg(not(target_os = "linux"))]
fn x11_cursor_position() -> Option<Pos2> {
    None
}

pub fn global_cursor_position() -> Option<Pos2> {
    if hyprland_env()
        && let Some(position) = hypr_cursor_position()
    {
        return Some(position);
    }
    x11_cursor_position()
}

pub fn own_window_geometry(pid: u32) -> Option<WindowGeometry> {
    if hyprland_env() {
        let output = Command::new("hyprctl").args(["-j", "clients"]).output().ok()?;
        if !output.status.success() {
            return None;
        }
        let clients: Vec<Value> = serde_json::from_slice(&output.stdout).ok()?;
        for client in clients {
            if client.get("pid").and_then(Value::as_i64) != Some(pid as i64) {
                continue;
            }
            let at = client.get("at").and_then(Value::as_array)?;
            let size = client.get("size").and_then(Value::as_array)?;
            let x = at.first().and_then(Value::as_f64)? as f32;
            let y = at.get(1).and_then(Value::as_f64)? as f32;
            let w = size.first().and_then(Value::as_f64)? as f32;
            let h = size.get(1).and_then(Value::as_f64)? as f32;
            let visible = client
                .get("mapped")
                .and_then(Value::as_bool)
                .unwrap_or(true)
                && client
                    .get("visible")
                    .and_then(Value::as_bool)
                    .unwrap_or(true)
                && !client
                    .get("hidden")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
            return Some(WindowGeometry {
                rect: Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h)),
                visible,
            });
        }
    }
    None
}

#[cfg(unix)]
pub fn terminate_process(pid: u32) {
    if pid == 0 {
        return;
    }
    unsafe {
        libc::kill(pid as i32, libc::SIGTERM);
    }
}

#[cfg(not(unix))]
pub fn terminate_process(pid: u32) {
    let _ = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .output();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectf_contains_boundaries() {
        let rect = RectF {
            x: 100.0,
            y: 50.0,
            w: 200.0,
            h: 400.0,
        };
        assert!(rect.contains(Pos2::new(100.0, 50.0)));
        assert!(rect.contains(Pos2::new(300.0, 450.0)));
        assert!(rect.contains(Pos2::new(200.0, 250.0)));
        assert!(!rect.contains(Pos2::new(99.9, 250.0)));
        assert!(!rect.contains(Pos2::new(300.1, 250.0)));
        assert!(!rect.contains(Pos2::new(200.0, 450.1)));
    }

    #[test]
    fn ipc_adopt_verifies_token_and_preserves_drop_y() {
        let token = "test-secret-token".to_owned();
        let (port, mut rx) = start_ipc_server(token.clone()).expect("start ipc server");

        let bad_req = IpcRequest::Adopt {
            token: "wrong-token".into(),
            source_pid: 1,
            origin: "http://127.0.0.1:9999".into(),
            target_id: "T1".into(),
            url: "https://example.com".into(),
            title: "Example".into(),
            drop_y: Some(240.0),
        };
        let err = send_adopt(port, &bad_req).expect_err("wrong token must be rejected");
        assert!(err.to_string().contains("unauthorized"));

        let responder = std::thread::spawn(move || {
            let incoming = rx.blocking_recv().expect("incoming ipc");
            match incoming.request {
                IpcRequest::Adopt {
                    target_id, drop_y, ..
                } => {
                    assert_eq!(target_id, "T2");
                    assert_eq!(drop_y, Some(315.5));
                }
            }
            let _ = incoming.respond.send(IpcResponse::ok());
        });

        let good_req = IpcRequest::Adopt {
            token,
            source_pid: 2,
            origin: "http://127.0.0.1:9999".into(),
            target_id: "T2".into(),
            url: "https://example.com".into(),
            title: "Example".into(),
            drop_y: Some(315.5),
        };
        send_adopt(port, &good_req).expect("authorized adopt must succeed");
        responder.join().expect("responder finished");
    }
}
