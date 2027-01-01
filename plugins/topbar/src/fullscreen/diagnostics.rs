use super::*;

const LIMIT_MS: u64 = 120_000;

#[derive(Clone, Copy, Default)]
struct Sample {
    fg: isize,
    reason: u32,
    direct: bool,
    held_main: isize,
}

thread_local! {
    static SAMPLE: Cell<Sample> = Cell::new(Sample::default());
    static REASON: Cell<u32> = const { Cell::new(0) };
    static START: Cell<Option<u64>> = const { Cell::new(None) };
    static SEQ: Cell<usize> = const { Cell::new(0) };
    static LAST: Cell<Option<(bool, bool)>> = const { Cell::new(None) };
}

pub(super) fn record_reason(reason: u32) { REASON.set(reason); }

pub(super) fn record_sample(fg: HWND, direct: bool, held_main: isize) {
    SAMPLE.set(Sample { fg: fg as isize, reason: REASON.get(), direct, held_main });
}

unsafe fn prop(hwnd: HWND, name: &str, value: usize) {
    let _ = SetPropW(hwnd, wide(name).as_ptr(), value.saturating_add(1) as HANDLE);
}

fn coord(v: i32) -> usize { ((i64::from(v) << 1) ^ (i64::from(v) >> 31)) as usize }

unsafe fn rect_props(hwnd: HWND, names: [&str; 4], r: RECT) {
    for (name, value) in names.into_iter().zip([r.left, r.top, r.right, r.bottom]) {
        prop(hwnd, name, coord(value));
    }
}

pub(super) unsafe fn observe(hwnd: HWND, raw: bool, settled: bool, fs: bool, desk: bool, keep: bool, hides: bool) {
    let now = now_ms();
    let start = START.get().unwrap_or(now);
    START.set(Some(start));
    if now.saturating_sub(start) > LIMIT_MS { return; }
    let previous = LAST.replace(Some((fs, desk)));
    if previous == Some((fs, desk)) { return; }
    let sample = SAMPLE.get();
    let flags = u32::from(raw) | (u32::from(settled) << 1) | (u32::from(fs) << 2) | (u32::from(desk) << 3)
        | (u32::from(keep) << 4) | (u32::from(hides) << 5) | (u32::from(sample.direct) << 6)
        | (u32::from(cached_exclusive_ownership()) << 7);
    prop(hwnd, "WinRust.FsDiag.CurrentState", flags as usize);
    if previous.is_some() && !fs && !desk { return; }
    let fg = sample.fg as HWND;
    let sequence = SEQ.get().wrapping_add(2).max(2);
    SEQ.set(sequence);
    prop(hwnd, "WinRust.FsDiag.Seq", sequence - 1);
    prop(hwnd, "WinRust.FsDiag.Flags", flags as usize);
    prop(hwnd, "WinRust.FsDiag.Time", now as usize);
    prop(hwnd, "WinRust.FsDiag.FG", sample.fg as usize);
    prop(hwnd, "WinRust.FsDiag.CurrentFG", GetForegroundWindow() as usize);
    prop(hwnd, "WinRust.FsDiag.Track", FS_WND.get() as usize);
    prop(hwnd, "WinRust.FsDiag.Held", sample.held_main as usize);
    prop(hwnd, "WinRust.FsDiag.Reason", sample.reason as usize);
    prop(hwnd, "WinRust.FsDiag.Style", GetWindowLongW(fg, GWL_STYLE) as u32 as usize);
    prop(hwnd, "WinRust.FsDiag.ExStyle", GetWindowLongW(fg, GWL_EXSTYLE) as u32 as usize);
    let window_flags = u32::from(IsIconic(fg) != 0) | (u32::from(IsZoomed(fg) != 0) << 1) | (u32::from(IsWindowVisible(fg) != 0) << 2);
    prop(hwnd, "WinRust.FsDiag.WindowFlags", window_flags as usize);
    let mut quns = 0;
    let ok = windows_sys::Win32::UI::Shell::SHQueryUserNotificationState(&mut quns) >= 0;
    prop(hwnd, "WinRust.FsDiag.Quns", if ok { quns as usize } else { 0 });
    let mut r: RECT = zeroed();
    let _ = GetWindowRect(fg, &mut r);
    rect_props(hwnd, ["WinRust.FsDiag.L", "WinRust.FsDiag.T", "WinRust.FsDiag.R", "WinRust.FsDiag.B"], r);
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    let _ = GetMonitorInfoW(MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST), &mut mi);
    rect_props(hwnd, ["WinRust.FsDiag.ML", "WinRust.FsDiag.MT", "WinRust.FsDiag.MR", "WinRust.FsDiag.MB"], mi.rcMonitor);
    rect_props(hwnd, ["WinRust.FsDiag.WL", "WinRust.FsDiag.WT", "WinRust.FsDiag.WR", "WinRust.FsDiag.WB"], mi.rcWork);
    prop(hwnd, "WinRust.FsDiag.Seq", sequence);
}

#[cfg(test)]
#[test]
fn signed_monitor_coordinates_encode_without_pointer_null() {
    for (n, want) in [(0, 0), (1, 2), (-1, 1), (2560, 5120), (-1920, 3839)] {
        assert_eq!(coord(n), want);
    }
}
