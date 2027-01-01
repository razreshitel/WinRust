use std::fmt::Arguments;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetWindowRect, IsWindowVisible};

const WINDOW: Duration = Duration::from_secs(15);
const MAX_ROWS: usize = 4096;
static START: OnceLock<Instant> = OnceLock::new();
static ROWS: Mutex<Vec<String>> = Mutex::new(Vec::new());
const ACTIVATION_WINDOW: Duration = Duration::from_secs(90);
const MAX_ACTIVATIONS: usize = 512;
static ACTIVATIONS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn write_rows(out: &mut impl Write, rows: &Mutex<Vec<String>>, label: &str) -> io::Result<()> {
    let mut rows = rows.lock().unwrap_or_else(|e| e.into_inner());
    for row in rows.iter() { writeln!(out, "{row}")?; }
    writeln!(out, "trace {label} complete rows={}", rows.len())?;
    out.flush()?;
    rows.clear();
    Ok(())
}

pub(crate) fn begin() {
    if START.get().is_some() || !crate::appdata_file("topbar-startup-diagnostics.txt").is_file() { return; }
    let path = crate::appdata_file("topbar-startup-diagnostics.log");
    let Ok(mut file) = winrust_common::user_fs::run(|| {
        OpenOptions::new().write(true).create_new(true).share_mode(FILE_SHARE_READ).open(&path)
    }) else { return; };
    let wall_ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    if writeln!(file, "trace armed unix_ms={wall_ms} pid={}", std::process::id()).and_then(|_| file.flush()).is_err() { return; }
    if START.set(Instant::now()).is_err() { return; }
    let fallback = file.try_clone().ok();
    if std::thread::Builder::new().name("startup-trace".into()).spawn(move || {
        std::thread::sleep(WINDOW + Duration::from_secs(1));
        if let Err(e) = write_rows(&mut file, &ROWS, "startup") {
            let _ = writeln!(file, "trace startup write failed kind={:?}", e.kind());
        }
        let wait = START.get().map_or(ACTIVATION_WINDOW, |at| ACTIVATION_WINDOW.saturating_sub(at.elapsed()));
        std::thread::sleep(wait + Duration::from_secs(1));
        if let Err(e) = write_rows(&mut file, &ACTIVATIONS, "activation") {
            let _ = writeln!(file, "trace activation write failed kind={:?}", e.kind());
        }
    }).is_err() {
        if let Some(mut file) = fallback { let _ = writeln!(file, "trace worker launch failed"); }
    }
}

pub(crate) fn activation_active() -> bool {
    START.get().is_some_and(|at| at.elapsed() < ACTIVATION_WINDOW)
}

pub(crate) fn activation(args: Arguments<'_>) {
    let Some(at) = START.get() else { return; };
    let elapsed = at.elapsed();
    if elapsed >= ACTIVATION_WINDOW { return; }
    let mut rows = ACTIVATIONS.lock().unwrap_or_else(|e| e.into_inner());
    if rows.len() < MAX_ACTIVATIONS {
        rows.push(format!("{:06} ms {args}", elapsed.as_millis()));
    }
}

#[cfg(test)]
#[test]
fn trace_writes_completion_and_keeps_rows_if_write_fails() {
    struct Fails;
    impl Write for Fails {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> { Err(io::ErrorKind::PermissionDenied.into()) }
        fn flush(&mut self) -> io::Result<()> { Ok(()) }
    }
    let rows = Mutex::new(vec!["000001 ms event".into()]);
    assert!(write_rows(&mut Fails, &rows, "startup").is_err());
    assert_eq!(rows.lock().unwrap().len(), 1);
    let mut out = Vec::new();
    assert!(write_rows(&mut out, &rows, "startup").is_ok());
    assert_eq!(String::from_utf8(out).unwrap(), "000001 ms event\ntrace startup complete rows=1\n");
    assert!(rows.lock().unwrap().is_empty());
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
