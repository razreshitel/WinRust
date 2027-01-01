//! rust-explorer: the virtual Home page (Quick access pins, Favorites, and Recent files), like stock Windows 11 Explorer (#3650).

use crate::*;

/// Windows 11 Explorer's Home (Quick access) shell CLSID.
pub(crate) const HOME: &str = "::{F874310E-B6B7-47DC-BC84-B9E6B38F5903}";

/// Maximum recent files shown on Home so the page stays fast and scannable.
const HOME_RECENT_MAX: usize = 20;

pub(crate) fn is_home(p: &Path) -> bool { p.as_os_str() == HOME }

/// The Home page's shell address: on a command line, in start-dir.txt, or typed in the address bar.
pub(crate) fn is_home_address(address: &str) -> bool {
    let a = address.trim();
    let a = a.get(..6).filter(|s| s.eq_ignore_ascii_case("shell:")).map_or(a, |_| &a[6..]);
    a.eq_ignore_ascii_case(HOME)
        || a.eq_ignore_ascii_case("::{679F85CB-0220-4080-B29B-5540CC05AAB6}")
        || a.eq_ignore_ascii_case("HomeFolder")
        || a.eq_ignore_ascii_case("QuickAccess")
}

pub(crate) fn home_label() -> &'static str {
    t!("Главная", "Home", ar: "الرئيسية", ja: "ホーム", pt: "Início", zh: "主页", cs: "Domů", es: "Inicio", de: "Start", fr: "Accueil", tr: "Ana sayfa", tw: "首頁", ko: "홈", uk: "Головна", pl: "Strona główna")
}

/// Section headings for Home in group-id order: 0 = Quick access, 1 = Favorites, 2 = Recent files.
/// Empty sections are skipped automatically by `insert_headers` and `fill_icon_groups`.
pub(crate) fn group_titles() -> Vec<String> {
    vec![pins::heading().into(), labels::favorites_label().into(), finding::recent_label().into()]
}

fn folder_row(path: &Path, grp: i32) -> Row {
    // Never probe offline network shares synchronously while opening a new tab.
    let time = if !finding::remote(path) {
        fs::metadata(path).ok().map_or(0, |m| m.last_write_time())
    } else {
        0
    };
    Row { avail: 0, display_date: None, name: path.to_string_lossy().into_owned(), dir: true, size: SIZE_UNKNOWN, time, icon: -1, thumb: -2, hdr: false, grp }
}

fn native_group(entry: &sh::quick_access::HomeEntry, frequent: bool, recent: bool) -> Option<i32> {
    match (entry.folder, entry.pinned) {
        (true, true) => Some(0),
        (true, false) => frequent.then_some(0),
        (false, true) => Some(1),
        (false, false) => recent.then_some(2),
    }
}

fn native_row(entry: &sh::quick_access::HomeEntry, group: i32) -> Row {
    if entry.folder { return folder_row(&entry.path, group); }
    let data = (!finding::remote(&entry.path)).then(|| fs::metadata(&entry.path).ok()).flatten();
    let (size, time) = data.map_or((SIZE_UNKNOWN, 0), |m| (m.len(), m.last_access_time()));
    Row { avail: 0, display_date: None, name: entry.path.to_string_lossy().into_owned(), dir: false,
        size, time, icon: -1, thumb: -2, hdr: false, grp: group }
}

fn add_once(out: &mut Vec<Row>, row: Row) {
    if !out.iter().any(|r| pins::same_path(Path::new(&r.name), Path::new(&row.name))) { out.push(row); }
}

pub(crate) fn rows() -> Vec<Row> {
    let mut out = Vec::new();
    let known = pins::known_folders();
    for p in pins::load(&known) {
        if !p.as_os_str().is_empty() { add_once(&mut out, folder_row(&p, 0)); }
    }
    let native = sh::quick_access::home_entries();
    let frequent = finding::frequent_allowed();
    let recent = finding::recent_allowed();
    if let Some(entries) = native.as_ref() {
        for entry in entries.iter().filter(|e| native_group(e, frequent, recent) == Some(0)) {
            add_once(&mut out, native_row(entry, 0));
        }
    }
    for p in labels::folders() {
        if !p.as_os_str().is_empty() { add_once(&mut out, folder_row(&p, 1)); }
    }
    if let Some(entries) = native {
        for entry in entries.iter().filter(|e| native_group(e, frequent, recent) == Some(1)) {
            add_once(&mut out, native_row(entry, 1));
        }
        for entry in entries.iter().filter(|e| native_group(e, frequent, recent) == Some(2)).take(HOME_RECENT_MAX) {
            add_once(&mut out, native_row(entry, 2));
        }
    } else if recent {
        for row in finding::home_recent_rows(HOME_RECENT_MAX) { add_once(&mut out, row); }
    }
    out
}

pub(crate) fn favorite_file(path: &Path) -> bool {
    is_home(&cur_dir()) && !ui::searching() && ST.with_borrow(|st| st.rows.iter()
        .any(|r| !r.hdr && !r.dir && r.grp == 1 && pins::same_path(Path::new(&r.name), path)))
}

pub(crate) fn favorite_action_label(add: bool) -> &'static str {
    if add { t!("Добавить в избранное", "Add to Favorites") }
    else { t!("Удалить из избранного", "Remove from Favorites") }
}

pub(crate) fn refresh_open(h: HWND) {
    if !desk() && is_home(&cur_dir()) && !ui::searching() { reload_kept(h); }
}

pub(crate) fn activated(h: HWND) {
    use std::{cell::Cell, time::{Duration, Instant}};
    thread_local! { static LAST: Cell<Option<Instant>> = const { Cell::new(None) }; }
    if !is_home(&cur_dir()) || ui::searching() || crate::listing::loading() || jobs::busy() { return; }
    let now = Instant::now();
    if LAST.get().is_none_or(|last| now.duration_since(last) >= Duration::from_secs(1)) {
        LAST.set(Some(now));
        refresh_open(h);
    }
}

/// Sorts Home rows inside each section while keeping Quick access, Favorites, and Recent separate.
pub(crate) fn sort_rows_in_groups(rows: &mut [Row], col: usize, asc: bool) {
    let mut sections: [Vec<Row>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for r in rows.iter() {
        let g = (r.grp.max(0) as usize).min(2);
        sections[g].push(r.clone());
    }
    let mut i = 0;
    for (g, sec) in sections.iter_mut().enumerate() {
        sort_rows(sec, col, asc, None);
        for r in sec.drain(..) {
            let mut r = r;
            r.grp = g as i32;
            rows[i] = r;
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_home_groups_separate_pins_favorites_and_history() {
        let entry = |folder, pinned| sh::quick_access::HomeEntry { path: r"C:\Example".into(), folder, pinned };
        assert_eq!(native_group(&entry(true, true), false, false), Some(0));
        assert_eq!(native_group(&entry(false, true), false, false), Some(1));
        assert_eq!(native_group(&entry(true, false), true, false), Some(0));
        assert_eq!(native_group(&entry(true, false), false, true), None);
        assert_eq!(native_group(&entry(false, false), false, true), Some(2));
        assert_eq!(native_group(&entry(false, false), true, false), None);
    }

    #[test]
    fn home_is_known_by_its_shell_addresses() {
        for a in [
            HOME,
            "::{f874310e-b6b7-47dc-bc84-b9e6b38f5903}",
            "shell:::{F874310E-B6B7-47DC-BC84-B9E6B38F5903}",
            "shell:HomeFolder",
            "SHELL:quickaccess",
            "shell:::{679F85CB-0220-4080-B29B-5540CC05AAB6}",
        ] {
            assert!(is_home_address(a), "{a}");
        }
        for a in ["", "Home", THIS_PC, NETWORK, r"C:\Users\me", "shell:MyComputerFolder"] {
            assert!(!is_home_address(a), "{a}");
        }
    }

    #[test]
    fn home_behaves_as_a_virtual_page() {
        let home = Path::new(HOME);
        assert!(is_home(home));
        assert!(no_folder(home));
        assert_eq!(up_target(home), None);
        assert_eq!(label(home), home_label());
        assert_eq!(address_text(home), home_label());
    }

    #[test]
    fn sort_rows_in_groups_preserves_section_order() {
        let mk = |name: &str, dir: bool, grp: i32| Row { avail: 0,
            display_date: None, name: name.into(), dir, size: 10, time: 0, icon: -1, thumb: -2, hdr: false, grp,
        };
        let mut rows = vec![
            mk(r"C:\Users\me\Videos", true, 0),
            mk(r"C:\Users\me\Desktop", true, 0),
            mk(r"C:\Work\z.txt", false, 2),
            mk(r"C:\Work\a.txt", false, 2),
        ];
        sort_rows_in_groups(&mut rows, 0, true);
        let names: Vec<_> = rows.iter().map(|r| (r.name.as_str(), r.grp)).collect();
        assert_eq!(names, [
            (r"C:\Users\me\Desktop", 0),
            (r"C:\Users\me\Videos", 0),
            (r"C:\Work\a.txt", 2),
            (r"C:\Work\z.txt", 2),
        ]);
    }
}
