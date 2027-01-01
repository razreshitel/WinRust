//! Per-user options shared with other shell components. Only reset keys this build exposes.
use super::*;

pub(super) fn get(name: &str, default: u32) -> u32 {
    i18n::user_prefs::get(name, default)
}

pub(super) fn put(name: &str, value: u32) {
    if i18n::user_prefs::set(name, value) {
        unsafe { crate::runtime_preferences::publish(BAR.load(Relaxed) as HWND); }
    } else {
        unsafe {
            MessageBoxW(WIN.get(), wide(t!("Не удалось сохранить параметр", "Could not save setting", es: "No se pudo guardar el ajuste", ar: "تعذّر حفظ الإعداد", tw: "無法儲存設定", fr: "Impossible d’enregistrer le réglage", de: "Einstellung konnte nicht gespeichert werden", tr: "Ayar kaydedilemedi", pl: "Nie udało się zapisać ustawienia")).as_ptr(),
                wide(title()).as_ptr(), MB_ICONERROR);
        }
    }
}

fn enabled(name: &str, default: bool) -> bool {
    if name == i18n::user_prefs::DRAG_PREVIEWS { i18n::user_prefs::drag_previews() } else { get(name, u32::from(default)) != 0 }
}

pub(super) fn switch(name: &'static str, label: &str, default: bool) -> Row {
    toggle(label, enabled(name, default), move || put(name, u32::from(!enabled(name, default)))).preference(name)
}

pub(super) unsafe fn reset() {
    for name in rows_extra::windows_rows().iter().filter_map(|row| row.preference) {
        i18n::user_prefs::delete(name);
    }
}

#[test]
fn window_preferences_are_unique_and_searchable() {
    let rows = unsafe { rows_extra::windows_rows() };
    let mut keys = std::collections::HashSet::new();
    for row in rows.iter().filter(|row| row.preference.is_some()) {
        assert!(keys.insert(row.preference.unwrap()));
        assert!(row.live() && !row.label.is_empty());
        assert!(row_matches(&row.label, &row.hint, &row.label));
    }
    assert!(!keys.is_empty());
}
