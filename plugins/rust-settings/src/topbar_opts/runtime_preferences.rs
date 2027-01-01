//! Reads the running bar's effective settings.
use super::*;
use winrust_common::topbar_config::RuntimePreference as Preference;

pub(super) fn read(p: Preference) -> Option<u32> {
    let hwnd = look::topbar_hwnd();
    if hwnd.is_null() { return None; }
    let raw = unsafe { GetPropW(hwnd, wide(p.property()).as_ptr()) } as usize;
    p.decode(raw)
}

pub(super) fn write(p: Preference, value: u32) -> Option<bool> {
    if !p.accepts(value) { return Some(false); }
    let hwnd = look::topbar_hwnd();
    if hwnd.is_null() || read(p).is_none() { return None; }
    let msg = unsafe { RegisterWindowMessageW(wide(winrust_common::topbar_config::PREFERENCE_MESSAGE).as_ptr()) };
    let mut result = 0usize;
    let sent = msg != 0 && unsafe { SendMessageTimeoutW(hwnd, msg, p as usize, value as isize, SMTO_ABORTIFHUNG, 700, &mut result) } != 0;
    Some(sent && p.decode(result) == Some(value) && read(p) == Some(value))
}

pub(super) fn attention() -> u32 {
    read(Preference::Attention).unwrap_or_else(|| {
        let Some(dir) = appdata_dir() else { return 2; };
        match std::fs::read_to_string(dir.join("topbar-attention.txt")) {
            Ok(text) => text.trim_start_matches('\u{feff}').trim().parse::<u32>().ok().filter(|&v| v <= 2).unwrap_or(2),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
            Err(_) => 2,
        }
    })
}

pub(super) fn set_attention(value: u32) {
    if write(Preference::Attention, value).is_none() {
        if let Some(dir) = appdata_dir() { let _ = winrust_common::user_fs::write_atomic(dir.join("topbar-attention.txt"), value.to_string()); }
        reload_topbar(0);
    }
}

pub(super) fn own_monitor() -> u32 {
    let v = read(Preference::OwnMonitor).unwrap_or_else(|| read_opt("topbar-own-monitor.txt"));
    if Preference::OwnMonitor.accepts(v) { v } else { 0 }
}

pub(super) fn set_own_monitor(value: u32) {
    if !Preference::OwnMonitor.accepts(value) { return; }
    if write(Preference::OwnMonitor, value).is_none() { write_opt("topbar-own-monitor.txt", value, 0); }
}

pub(super) fn drag() -> bool { read(Preference::DragPreviews).map_or_else(winrust_common::user_prefs::drag_previews, |v| v != 0) }
