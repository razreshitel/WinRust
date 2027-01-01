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

pub(super) fn set_file(p: Preference, value: u32) {
    let Some(name) = p.file_name().filter(|_| p.accepts(value)) else { return; };
    if write(p, value).is_none() {
        if let Some(dir) = appdata_dir() { let _ = winrust_common::user_fs::write_atomic(dir.join(name), value.to_string()); }
        reload_topbar(0);
    }
}

pub(super) fn boolean(p: Preference) -> Option<bool> {
    if p.max_value() != 1 { return None; }
    let file = p.file_name()?;
    Some(read(p).unwrap_or_else(|| read_opt(file)) != 0)
}

pub(super) fn toggle_boolean(p: Preference) {
    if let Some(on) = boolean(p) { set_file(p, u32::from(!on)); }
}

pub(super) fn set_attention(value: u32) { set_file(Preference::Attention, value); }

pub(super) fn own_monitor() -> u32 {
    let v = read(Preference::OwnMonitor).unwrap_or_else(|| read_opt("topbar-own-monitor.txt"));
    if Preference::OwnMonitor.accepts(v) { v } else { 0 }
}

pub(super) fn set_own_monitor(value: u32) { set_file(Preference::OwnMonitor, value); }

pub(super) fn drag() -> bool { read(Preference::DragPreviews).map_or_else(winrust_common::user_prefs::drag_previews, |v| v != 0) }
