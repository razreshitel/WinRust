use std::cell::RefCell;
use std::fmt::Arguments;
use std::fs::{File, OpenOptions};
use std::path::Path;
use windows_sys::Win32::System::Diagnostics::Debug::OutputDebugStringW;
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows_sys::Win32::UI::Shell::SHQueryUserNotificationState;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetWindowLongW, GetWindowRect, IsIconic, IsWindowVisible, GWL_EXSTYLE, GWL_STYLE};

const WINDOW: Duration = Duration::from_secs(15);
const MAX_ROWS: usize = 4096;
static START: OnceLock<Instant> = OnceLock::new();
static ROWS: Mutex<Vec<String>> = Mutex::new(Vec::new());
const ACTIVATION_WINDOW: Duration = Duration::from_secs(180);
const MAX_ACTIVATIONS: usize = 2048;
const MAX_FULLSCREEN: usize = 2048;
static ACTIVATIONS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static FULLSCREEN_ROWS: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[derive(Debug, PartialEq, Eq)]
struct FsSample {
    fg: usize,
    pid: u32,
    class: String,
    style: u32,
    exstyle: u32,
    iconic: bool,
    fg_rect: [i32; 4],
    fg_monitor: [i32; 4],
    fg_work: [i32; 4],
    bar_monitor: [i32; 4],
    bar_work: [i32; 4],
    bar_rect: [i32; 4],
    quns: Option<i32>,
    exclusive: bool,
    old_fs: bool,
    raw_fs: bool,
    settled_fs: bool,
    hide_fs: bool,
    secondary_fs: bool,
    old_desk: bool,
    hide_desk: bool,
    auto_hide: bool,
    over_edge: bool,
    bar_visible: bool,
}

thread_local! { static LAST_FS: RefCell<Option<FsSample>> = const { RefCell::new(None) }; }

fn rect_array(r: RECT) -> [i32; 4] { [r.left, r.top, r.right, r.bottom] }

unsafe fn monitor_rects(w: HWND) -> ([i32; 4], [i32; 4]) {
    let mut m: MONITORINFO = std::mem::zeroed();
    m.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    if w.is_null() || GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mut m) == 0 { return ([0; 4], [0; 4]); }
    (rect_array(m.rcMonitor), rect_array(m.rcWork))
}

pub(crate) unsafe fn fullscreen_sample(bar: HWND, fg: HWND, raw_fs: bool, settled_fs: bool, hide_fs: bool, secondary_fs: bool, hide_desk: bool, auto_hide: bool, over_edge: bool) {
    if !activation_active() { return; }
    let mut name = [0u16; 64];
    let len = if fg.is_null() { 0 } else { GetClassNameW(fg, name.as_mut_ptr(), name.len() as i32).max(0) as usize };
    let mut r = RECT::default();
    let mut b = RECT::default();
    GetWindowRect(fg, &mut r);
    GetWindowRect(bar, &mut b);
    let (fg_monitor, fg_work) = monitor_rects(fg);
    let (bar_monitor, bar_work) = monitor_rects(bar);
    let mut quns = 0;
    let valid_quns = SHQueryUserNotificationState(&mut quns) >= 0;
    let sample = FsSample {
        fg: fg as usize, pid: crate::pid_of(fg), class: String::from_utf16_lossy(&name[..len]),
        style: GetWindowLongW(fg, GWL_STYLE) as u32, exstyle: GetWindowLongW(fg, GWL_EXSTYLE) as u32,
        iconic: IsIconic(fg) != 0, fg_rect: rect_array(r), fg_monitor, fg_work, bar_monitor, bar_work, bar_rect: rect_array(b),
        quns: valid_quns.then_some(quns), exclusive: crate::cached_exclusive_ownership(),
        old_fs: crate::FULLSCREEN.load(std::sync::atomic::Ordering::Relaxed), raw_fs, settled_fs, hide_fs, secondary_fs,
        old_desk: crate::DESK_HIDE.load(std::sync::atomic::Ordering::Relaxed), hide_desk, auto_hide, over_edge,
        bar_visible: IsWindowVisible(bar) != 0,
    };
    LAST_FS.with_borrow_mut(|last| {
        if last.as_ref() == Some(&sample) { return; }
        let mut rows = FULLSCREEN_ROWS.lock().unwrap_or_else(|e| e.into_inner());
        if rows.len() < MAX_FULLSCREEN {
            let at = START.get().map_or(0, |at| at.elapsed().as_millis());
            rows.push(format!("{at:06} ms fullscreen decision {sample:?}"));
        }
        *last = Some(sample);
    });
}

fn write_rows(out: &mut impl Write, rows: &Mutex<Vec<String>>, label: &str) -> io::Result<()> {
    let mut rows = rows.lock().unwrap_or_else(|e| e.into_inner());
    for row in rows.iter() { writeln!(out, "{row}")?; }
    writeln!(out, "trace {label} complete rows={}", rows.len())?;
    out.flush()?;
    rows.clear();
    Ok(())
}

fn debug(message: &str) {
    let line = format!("WinRust startup trace: {message}");
    let wide: Vec<u16> = line.encode_utf16().chain([0]).collect();
    unsafe { OutputDebugStringW(wide.as_ptr()); }
}

fn marker_check(path: &Path) -> bool {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => true,
        Ok(_) => { debug("marker is not a file"); false }
        Err(e) => { debug(&format!("marker metadata error kind={:?} raw={:?}", e.kind(), e.raw_os_error())); false }
    }
}

fn open_trace(path: &Path) -> Result<File, i32> {
    match winrust_common::launch::with_user_rights(|| {
        OpenOptions::new().write(true).create_new(true).share_mode(FILE_SHARE_READ).open(path)
    }) {
        None => { debug("user token unavailable"); Err(12) }
        Some(Err(e)) => { debug(&format!("file open error kind={:?} raw={:?}", e.kind(), e.raw_os_error())); Err(13) }
        Some(Ok(file)) => Ok(file),
    }
}

fn arm(file: &mut File) -> bool {
    let wall_ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    match writeln!(file, "trace armed unix_ms={wall_ms} pid={}", std::process::id()).and_then(|_| file.flush()) {
        Ok(()) => true,
        Err(e) => { debug(&format!("header write error kind={:?} raw={:?}", e.kind(), e.raw_os_error())); false }
    }
}

pub(crate) fn self_test() -> i32 {
    let Some(appdata) = std::env::var_os("APPDATA") else { return 65; };
    let root = std::path::PathBuf::from(appdata);
    if !root.is_absolute() || !root.is_dir() { return 65; }
    let pid = std::process::id();
    let marker = root.join(format!("topbar-startup-selftest-{pid}.txt"));
    let log = root.join(format!("topbar-startup-selftest-{pid}.log"));
    let m = match open_trace(&marker) {
        Ok(m) => m,
        Err(code) => return code,
    };
    drop(m);
    let status = if !marker_check(&marker) {
        11
    } else {
        match open_trace(&log) {
            Err(code) => code,
            Ok(mut file) => {
                let rows = Mutex::new(vec!["000001 ms self-test".into()]);
                let code = if !arm(&mut file) { 14 }
                    else if write_rows(&mut file, &rows, "self-test").is_err() { 15 }
                    else { 0 };
                drop(file);
                let read = std::fs::read_to_string(&log);
                let valid = read.is_ok_and(|s| s.starts_with("trace armed ") && s.contains("trace self-test complete rows=1"));
                if winrust_common::user_fs::remove_file(&log).is_err() { 17 }
                else if code != 0 { code }
                else if !valid { 16 }
                else { 0 }
            }
        }
    };
    if winrust_common::user_fs::remove_file(&marker).is_err() { 17 } else { status }
}

fn trace_file(path: &Path) -> Option<File> {
    let mut file = open_trace(path).ok()?;
    if arm(&mut file) { debug("trace armed"); }
    else { debug("trace header failed; retaining handle"); }
    Some(file)
}

fn retry_file<T>(initial: Option<T>, mut open: impl FnMut() -> Option<T>, mut wait: impl FnMut(Duration)) -> Option<T> {
    if initial.is_some() { return initial; }
    for ms in [250, 750, 1500] {
        wait(Duration::from_millis(ms));
        if let Some(file) = open() { return Some(file); }
    }
    None
}

fn wait_until(window: Duration) {
    let delay = START.get().map_or(window, |at| window.saturating_sub(at.elapsed()));
    std::thread::sleep(delay);
}

pub(crate) fn begin() {
    if START.get().is_some() || !marker_check(&crate::appdata_file("topbar-startup-diagnostics.txt")) { return; }
    if START.set(Instant::now()).is_err() { return; }
    let path = crate::appdata_file("topbar-startup-diagnostics.log");
    let file = trace_file(&path);
    let fallback = file.as_ref().and_then(|f| f.try_clone().ok());
    if std::thread::Builder::new().name("startup-trace".into()).spawn(move || {
        let Some(mut file) = retry_file(file, || trace_file(&path), std::thread::sleep) else {
            debug("trace open retries exhausted");
            return;
        };
        wait_until(WINDOW + Duration::from_secs(1));
        if let Err(e) = write_rows(&mut file, &ROWS, "startup") {
            let _ = writeln!(file, "trace startup write failed kind={:?}", e.kind());
        }
        wait_until(ACTIVATION_WINDOW + Duration::from_secs(1));
        if let Err(e) = write_rows(&mut file, &ACTIVATIONS, "activation") {
            let _ = writeln!(file, "trace activation write failed kind={:?}", e.kind());
        }
        if let Err(e) = write_rows(&mut file, &FULLSCREEN_ROWS, "fullscreen") {
            let _ = writeln!(file, "trace fullscreen write failed kind={:?}", e.kind());
        }
    }).is_err() {
        debug("worker launch failed");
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
fn trace_retries_are_bounded_and_skip_when_already_open() {
    let mut delays = Vec::new();
    let mut calls = 0;
    let file = retry_file(None, || {
        calls += 1;
        (calls == 2).then_some(7)
    }, |d| delays.push(d.as_millis()));
    assert_eq!(file, Some(7));
    assert_eq!(calls, 2);
    assert_eq!(delays, [250, 750]);
    delays.clear();
    assert_eq!(retry_file(None::<i32>, || None, |d| delays.push(d.as_millis())), None);
    assert_eq!(delays, [250, 750, 1500]);
    assert_eq!(retry_file(Some(8), || panic!("unexpected open"), |_| panic!("unexpected wait")), Some(8));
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
