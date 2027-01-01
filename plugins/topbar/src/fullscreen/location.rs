use super::*;
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};

pub(crate) const FS_LOCATION_CHANGED: u32 = WM_APP + 95;

thread_local! {
    static WATCH: Cell<(u32, u32, HWINEVENTHOOK)> = const { Cell::new((0, 0, null_mut())) };
    static PENDING: Cell<isize> = const { Cell::new(0) };
}

unsafe extern "system" fn location_event(_: HWINEVENTHOOK, _: u32, w: HWND, id: i32, child: i32, _: u32, _: u32) {
    if id != 0 || child != 0 || w.is_null() || w as isize != FS_WND.get() || PENDING.get() == w as isize {
        return;
    }
    let bar = BAR.load(Relaxed) as HWND;
    if bar.is_null() { return; }
    PENDING.set(w as isize);
    if PostMessageW(bar, FS_LOCATION_CHANGED, w as usize, 0) == 0 { PENDING.set(0); }
}

pub(super) unsafe fn watch_fullscreen_location(active: bool) {
    let w = if active { FS_WND.get() as HWND } else { null_mut() };
    let mut pid = 0;
    let tid = if w.is_null() { 0 } else { GetWindowThreadProcessId(w, &mut pid) };
    let (old_pid, old_tid, old_hook) = WATCH.get();
    if (pid, tid) == (old_pid, old_tid) { return; }
    if !old_hook.is_null() { UnhookWinEvent(old_hook); }
    let hook = if pid != 0 && tid != 0 {
        SetWinEventHook(0x800B, 0x800B, null_mut(), Some(location_event), pid, tid, 2)
    } else {
        null_mut()
    };
    WATCH.set((pid, tid, hook));
}

pub(crate) unsafe fn on_fullscreen_location(hwnd: HWND, w: isize) {
    if PENDING.get() != w { return; }
    PENDING.set(0);
    if w != 0 && w == FS_WND.get() { fs_update(hwnd); }
}
