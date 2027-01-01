use std::fmt::Arguments;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetWindowRect, IsWindowVisible};

const WINDOW: Duration = Duration::from_secs(15);
const MAX_ROWS: usize = 4096;
static START: OnceLock<Instant> = OnceLock::new();
static ROWS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub(crate) fn begin() {
    if !crate::appdata_file("topbar-startup-diagnostics.txt").is_file() { return; }
    if START.set(Instant::now()).is_err() { return; }
    let wall_ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    record(format_args!("trace start unix_ms={wall_ms} pid={}", std::process::id()));
    let _ = std::thread::Builder::new().name("startup-trace".into()).spawn(|| {
        std::thread::sleep(WINDOW + Duration::from_secs(1));
        let rows = std::mem::take(&mut *ROWS.lock().unwrap_or_else(|e| e.into_inner()));
        let _ = winrust_common::user_fs::write(crate::appdata_file("topbar-startup-diagnostics.log"), rows.join("\n"));
    });
}

pub(crate) fn active() -> bool {
    START.get().is_some_and(|at| at.elapsed() < WINDOW)
}

pub(crate) fn record(args: Arguments<'_>) {
    let Some(at) = START.get() else { return; };
    let elapsed = at.elapsed();
    if elapsed >= WINDOW { return; }
    let mut rows = ROWS.lock().unwrap_or_else(|e| e.into_inner());
    if rows.len() < MAX_ROWS {
        rows.push(format!("{:06} ms {args}", elapsed.as_millis()));
    }
}


pub(crate) unsafe fn tray_event(w: HWND, ev: u32) {
    if !active() || w.is_null() || !matches!(ev, 0x8002 | 0x8003 | 0x8017 | 0x8018) { return; }
    let mut name = [0u16; 32];
    let len = GetClassNameW(w, name.as_mut_ptr(), name.len() as i32).max(0) as usize;
    let class = String::from_utf16_lossy(&name[..len]);
    if !matches!(class.as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") { return; }
    let mut r = RECT::default();
    let mut m: MONITORINFO = std::mem::zeroed();
    m.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    let mon = MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST);
    if GetWindowRect(w, &mut r) == 0 || mon.is_null() || GetMonitorInfoW(mon, &mut m) == 0 { return; }
    let screen = m.rcMonitor;
    let work = m.rcWork;
    record(format_args!("native event={ev:x} class={class} hwnd={w:?} pid={} visible={} rect=({},{},{},{}) monitor=({},{},{},{}) work=({},{},{},{})",
        crate::pid_of(w), IsWindowVisible(w), r.left, r.top, r.right, r.bottom, screen.left, screen.top, screen.right, screen.bottom,
        work.left, work.top, work.right, work.bottom));
}
