//! Runtime preference authority.
use super::*;
use i18n::topbar_config::RuntimePreference as Preference;

fn value(p: Preference) -> u32 {
    match p {
        Preference::Attention => opt(Opt::Attention).min(2),
        Preference::OwnMonitor => opt(Opt::OwnMonitor).min(2),
        Preference::DragPreviews => u32::from(i18n::user_prefs::drag_previews()),
        Preference::NoTrayLine => u32::from(opt(Opt::NoTrayLine) != 0),
    }
}

pub(crate) unsafe fn publish(hwnd: HWND) {
    if hwnd.is_null() { return; }
    for p in Preference::ALL {
        SetPropW(hwnd, wide(p.property()).as_ptr(), (value(p) as usize + 1) as HANDLE);
    }
}

pub(crate) unsafe fn apply(hwnd: HWND, id: usize, raw: isize) -> usize {
    let Some((p, value)) = i18n::topbar_config::preference_request(id, raw) else { return 0; };
    let saved = match p {
        Preference::Attention => options::set_runtime_file_opt(Opt::Attention, value),
        Preference::OwnMonitor => options::set_runtime_file_opt(Opt::OwnMonitor, value),
        Preference::DragPreviews => i18n::user_prefs::set(i18n::user_prefs::DRAG_PREVIEWS, value),
        Preference::NoTrayLine => options::set_runtime_file_opt(Opt::NoTrayLine, value),
    };
    if !saved { return 0; }
    if p == Preference::OwnMonitor { thumbs::hide_preview(); refresh_buttons(); second::invalidate(); InvalidateRect(hwnd, null(), 0); }
    if p == Preference::Attention { sync_attention(hwnd); }
    if p == Preference::NoTrayLine { relook(false); second::invalidate(); InvalidateRect(hwnd, null(), 0); }
    publish(hwnd);
    settings::invalidate();
    value as usize + 1
}

#[cfg(test)]
#[test]
fn invalid_runtime_requests_preserve_window_property() {
    unsafe {
        let hwnd = CreateWindowExW(0, wide("STATIC").as_ptr(), null(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), GetModuleHandleW(null()), null());
        assert!(!hwnd.is_null());
        let key = wide(Preference::Attention.property());
        assert_ne!(SetPropW(hwnd, key.as_ptr(), 3usize as HANDLE), 0);
        assert_eq!(apply(hwnd, 999, 2), 0);
        assert_eq!(apply(hwnd, Preference::Attention as usize, -1), 0);
        assert_eq!(apply(hwnd, Preference::Attention as usize, 3), 0);
        assert_eq!(Preference::Attention.decode(GetPropW(hwnd, key.as_ptr()) as usize), Some(2));
        let line = wide(Preference::NoTrayLine.property());
        assert_ne!(SetPropW(hwnd, line.as_ptr(), 2usize as HANDLE), 0);
        assert_eq!(apply(hwnd, Preference::NoTrayLine as usize, 2), 0);
        assert_eq!(apply(hwnd, Preference::NoTrayLine as usize, -1), 0);
        assert_eq!(Preference::NoTrayLine.decode(GetPropW(hwnd, line.as_ptr()) as usize), Some(1));
        RemovePropW(hwnd, line.as_ptr());
        RemovePropW(hwnd, key.as_ptr());
        DestroyWindow(hwnd);
    }
}
