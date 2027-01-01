//! topbar: tray icon clicks, bar vs overflow ordering, and persisted overflow order.

use super::*;
use super::prefs;

thread_local! {
    pub(super) static OVER_ORDER: RefCell<OverflowOrder> = RefCell::new(OverflowOrder::read(appdata_file("topbar-overflow-order.txt")));
    static LAST_CLICK: Cell<(usize, u32, u32)> = const { Cell::new((0, 0, 0)) }; // (icon window, icon id, tick) of the last left click
}


pub(super) fn packed_position(pt: POINT) -> usize {
    ((pt.x as u32 & 0xffff) | (pt.y as u32) << 16) as usize
}

pub(super) unsafe fn post_icon(hwnd: HWND, uid: u32, cb: u32, ver: u32, ev: u32) {
    let mut pt = POINT::default();
    if ver >= 4 { GetCursorPos(&mut pt); }
    post_icon_at(hwnd, uid, cb, ver, ev, pt);
}

pub(super) unsafe fn post_icon_at(hwnd: HWND, uid: u32, cb: u32, ver: u32, ev: u32, pt: POINT) {
    if ver >= 4 {
        PostMessageW(hwnd, cb, packed_position(pt), (ev | (uid & 0xffff) << 16) as isize);
    } else {
        PostMessageW(hwnd, cb, uid as usize, ev as isize);
    }
}

/// Posts the same messages explorer would for a click on the icon; the app shows its own window or menu.
pub(crate) unsafe fn tray_click(t: (HWND, u32, u32, u32), left: bool) {
    let (hwnd, uid, cb, ver) = t;
    if cb == 0 || hwnd.is_null() {
        return;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, &mut pid);
    AllowSetForegroundWindow(pid); // so the app can bring its popup menu to the front
    let post = |ev| post_icon(hwnd, uid, cb, ver, ev);
    // what Explorer sends: the raw button messages always, plus NIN_SELECT / WM_CONTEXTMENU from version 3 on
    // (Explorer sends these for version 3 icons too, and icons that only show their menu on WM_CONTEXTMENU missed
    // the right click when it was sent only for version 4). Many apps open only on the button-up or the double click
    // (Steam), so NIN_SELECT alone left them dead (#115).
    let now = windows_sys::Win32::System::SystemInformation::GetTickCount();
    let prev = if left { LAST_CLICK.replace((hwnd as usize, uid, now)) } else { (0, 0, 0) };
    let double = left && (prev.0, prev.1) == (hwnd as usize, uid) && now.wrapping_sub(prev.2) <= GetDoubleClickTime();
    if double {
        LAST_CLICK.set((0, 0, 0)); // a third click starts a new pair
    }
    match (left, ver >= 3) {
        (true, v3) => {
            [WM_LBUTTONDOWN, WM_LBUTTONUP].into_iter().for_each(post);
            if v3 { post(0x400); } // NIN_SELECT
            if double { post(WM_LBUTTONDBLCLK); }
        }
        (false, v3) => {
            [WM_RBUTTONDOWN, WM_RBUTTONUP].into_iter().for_each(post);
            if v3 { post(WM_CONTEXTMENU); }
        }
    }
}

fn with_tray<R>(f: impl FnOnce(&[TIcon], &[String], bool) -> R) -> R {
    let all = show_all_icons();
    SHOWN.with_borrow(|shown| TAPPS.with_borrow(|icons| f(icons, shown.as_deref().unwrap_or_default(), all)))
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_SHOWN_FILE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

fn shown_file() -> PathBuf {
    #[cfg(test)]
    if let Some(path) = TEST_SHOWN_FILE.with_borrow(Clone::clone) { return path; }
    appdata_file("topbar-tray.txt")
}

fn kept(icon: &TIcon, shown: &[String], all: bool) -> bool {
    prefs::rank(shown, &icon.key, &icon.visibility_key, all).is_some()
}

/// Indices into TAPPS of the icons kept on the bar; the rest live in the chevron flyout ("every icon" keeps none there).
pub(crate) fn bar_idx() -> Vec<usize> {
    if second::hides().tray {
        return Vec::new();
    }
    with_tray(|t, shown, all| {
        let visible = t.iter().enumerate().filter(|(_, icon)| !icon.hidden);
        if shown.is_empty() {
            return if all { visible.map(|(i, _)| i).collect() } else { Vec::new() };
        }
        // Look up each rank once. The registration index breaks ties for duplicate and unsaved keys.
        let mut ranked: Vec<_> = visible.filter_map(|(i, icon)| {
            prefs::rank(shown, &icon.key, &icon.visibility_key, all).map(|rank| (rank, i))
        }).collect();
        ranked.sort_unstable();
        ranked.into_iter().map(|(_, i)| i).collect()
    })
}

/// Puts `key` where `target` is: before it when moving left, after it when moving right.
pub(super) fn move_key(list: &mut Vec<String>, key: &str, target: &str) {
    let find = |l: &[String], k: &str| l.iter().position(|x| x == k);
    let (Some(from), Some(to)) = (find(list, key), find(list, target)) else { return };
    let k = list.remove(from);
    list.insert(to, k);
}

fn move_registered(cur: &mut Vec<String>, keys: impl IntoIterator<Item = String>, key: &str, target: &str) {
    for k in keys {
        if !cur.contains(&k) { cur.push(k); }
    }
    move_key(cur, key, target);
}

/// A tray icon dragged onto another one on the bar.
pub(crate) fn drag_shown(key: &str, target: &str) {
    let mut cur = SHOWN.with_borrow(|s| s.clone()).unwrap_or_default();
    let mut keys: Vec<String> = TAPPS.with_borrow(|t| bar_idx().into_iter().map(|i| t[i].visibility_key.clone()).collect());
    if !keys.iter().any(|k| k == key) || !keys.iter().any(|k| k == target) { return; }
    move_key(&mut keys, key, target);
    prefs::ordered(&mut cur, keys);
    let _ = winrust_common::user_fs::write(shown_file(), prefs::durable_text(&cur));
    SHOWN.set(Some(cur));
    unsafe { second::invalidate(); }
}

/// Windows 11 keeps a "show on the taskbar" choice per icon (Settings, Personalization, Taskbar, other system tray icons):
/// The user may override these choices.
/// Windows 10 has only the global "Always show all icons", which `style::tray_all` follows.
pub(crate) fn windows_promoted() -> Option<Vec<String>> {
    if !winrust_common::win11() {
        return None;
    }
    use winrust_common::reg;
    const KEY: &str = r"HKCU\Control Panel\NotifyIconSettings";
    let shown: Vec<String> = reg::subkeys(KEY)
        .into_iter()
        .map(|id| format!(r"{KEY}\{id}"))
        .filter(|k| reg::get_dword(k, "IsPromoted") == Some(1))
        .filter_map(|k| {
            let exe = reg::get_text(&k, "ExecutablePath")?.to_lowercase();
            if let Some(guid) = reg::get_text(&k, "IconGuid").and_then(|s| prefs::guid_bytes(&s)) {
                return Some(format!("+{}", prefs::base_key(&exe, 0, guid)));
            }
            if exe.contains('\\') && let Some(uid) = reg::get_dword(&k, "UID") {
                return Some(format!("+{}", prefs::base_key(&exe, uid, [0; 16])));
            }
            exe.rsplit('\\').next().map(str::to_owned)
        })
        .collect();
    (!shown.is_empty()).then_some(shown)
}
/// True when the chevron has something to show: at least one tray icon lives only in its flyout.
pub(crate) fn chevron_shown() -> bool {
    !second::hides().tray && with_tray(|icons, shown, all| !all && icons.iter().any(|x| !x.hidden && !kept(x, shown, all)))
}

/// Bar slots of the tray: the icons kept on the bar, plus the chevron when it is shown.
pub(crate) fn tray_count() -> usize {
    if second::hides().tray { return 0; } // as `bar_idx`: the slots of icons this dock does not draw would stay as a clickable gap
    // Layout needs only the slot count. Leave both saved orders untouched.
    with_tray(|icons, shown, all| {
        let mut count = 0;
        let mut overflow = false;
        for icon in icons.iter().filter(|x| !x.hidden) {
            if kept(icon, shown, all) { count += 1; } else { overflow = true; }
        }
        count + usize::from(overflow)
    })
}

/// Bar slot of tray icon `k` (0-based among the icons kept on the bar): the chevron takes slot 0 when it is shown.
pub(crate) fn tray_slot(k: usize, chevron: bool) -> usize {
    k + usize::from(chevron)
}

// Overflow fixtures need an overflow even on machines configured to show every icon.
#[cfg(test)]
thread_local! {
    pub(crate) static TEST_SHOW_ALL: Cell<Option<bool>> = const { Cell::new(None) };
}

fn show_all_icons() -> bool {
    #[cfg(test)]
    if let Some(all) = TEST_SHOW_ALL.get() { return all; }
    i18n::style::tray_all()
}

pub(super) struct OverflowOrder { pub(super) file: PathBuf, pub(super) keys: Vec<String> }

impl OverflowOrder {
    pub(super) fn read(file: PathBuf) -> Self {
        let keys = std::fs::read_to_string(&file).unwrap_or_default().lines().map(str::to_owned).collect();
        Self { file, keys }
    }
}

pub(super) fn visibility_key(icons: &mut [TIcon], exe: &str, uid: u32, guid: [u8; 16], hwnd: HWND, skip: Option<usize>) -> String {
    if guid != [0; 16] { return prefs::base_key(exe, uid, guid); }
    if exe.is_empty() { return format!("\0{uid}:{:x}", hwnd as usize); }
    let base = prefs::base_key(exe, uid, guid);
    let instance = |h: HWND| format!("{base}\0{:x}", h as usize);
    let mut ambiguous = false;
    for (i, t) in icons.iter_mut().enumerate() {
        if Some(i) != skip && t.visibility_key.split('\0').next() == Some(base.as_str()) {
            ambiguous = true;
            if t.visibility_key == base { t.visibility_key = instance(t.hwnd); }
        }
    }
    if ambiguous { instance(hwnd) } else { base }
}

/// No restart-stable identity exists for identical non-GUID instances. Keep those distinct only for this run.
pub(super) fn overflow_key(icons: &mut [TIcon], exe: &str, uid: u32, guid: [u8; 16], hwnd: HWND) -> String {
    if guid != [0; 16] { return format!("{:032x}", u128::from_be_bytes(guid)); }
    if exe.is_empty() { return format!("\0{uid}:{:x}", hwnd as usize); }
    let base = if exe.rsplit('\\').next() == Some("intelgraphicssoftware.exe") { exe.to_owned() } else { prefs::base_key(exe, uid, guid) };
    let instance = |h: HWND, id: u32| format!("{base}\0{id}:{:x}", h as usize);
    let mut ambiguous = false;
    for t in icons {
        if t.overflow_key.split('\0').next() == Some(base.as_str()) {
            ambiguous = true;
            if t.overflow_key == base {
                t.overflow_key = instance(t.hwnd, t.uid);
                OVER_ORDER.with_borrow_mut(|order| {
                    if let Some(old) = order.keys.iter_mut().find(|k| **k == base) { old.clone_from(&t.overflow_key); }
                });
            }
        }
    }
    if ambiguous { return instance(hwnd, uid); }
    // All previous instances may have exited between drags. Claim their first position, discard stale handles.
    OVER_ORDER.with_borrow_mut(|order| {
        let mut first = true;
        order.keys.retain_mut(|k| {
            if k.split('\0').next() != Some(base.as_str()) { return true; }
            k.truncate(base.len());
            std::mem::replace(&mut first, false)
        });
    });
    base
}

pub(crate) fn drag_overflow(keys: impl IntoIterator<Item = String>, key: &str, target: &str) {
    // Keep places for absent apps. HWND-qualified keys can order indistinguishable instances now, never across restarts.
    let keys: Vec<_> = keys.into_iter().collect();
    OVER_ORDER.with_borrow_mut(|order| {
        let mut seen = std::collections::HashSet::new();
        order.keys.retain_mut(|k| {
            if let Some((base, _)) = k.split_once('\0') {
                if !keys.contains(k) {
                    if base.is_empty() || keys.iter().any(|live| live.split_once('\0').is_some_and(|(b, _)| b == base)) { return false; }
                    k.truncate(base.len()); // last instance disappeared: keep its durable place
                }
            }
            seen.insert(k.clone())
        });
        move_registered(&mut order.keys, keys, key, target);
        let mut saved = Vec::new();
        for k in &order.keys {
            let base = k.split('\0').next().unwrap_or_default();
            if !base.is_empty() && !saved.contains(&base) { saved.push(base); }
        }
        let _ = winrust_common::user_fs::write(&order.file, saved.join("\n"));
    });
}

/// Indices into TAPPS of the icons only the flyout shows (everything not kept on the bar).
pub(crate) fn over_idx() -> Vec<usize> {
    with_tray(|t, shown, all| {
        if all { return Vec::new(); }
        let mut cells: Vec<_> = (0..t.len()).filter(|&i| !t[i].hidden && !kept(&t[i], shown, all)).collect();
        OVER_ORDER.with_borrow(|order| {
            if !order.keys.is_empty() {
                cells.sort_by_key(|&i| order.keys.iter().position(|k| *k == t[i].overflow_key).unwrap_or(usize::MAX));
            }
        });
        cells
    })
}

/// Back to the icons a fresh install keeps on the bar.
pub(crate) fn reset_shown() {
    let _ = winrust_common::user_fs::remove_file(appdata_file("topbar-tray.txt"));
    SHOWN.set(windows_promoted());
    unsafe { second::invalidate(); }
    OVER_ORDER.with_borrow_mut(|order| { let _ = winrust_common::user_fs::remove_file(&order.file); order.keys.clear(); });
}

pub(crate) fn toggle_shown(key: &str) {
    let all = show_all_icons();
    let mut cur = SHOWN.with_borrow(|s| s.clone()).unwrap_or_default();
    let Some(was) = TAPPS.with_borrow(|t| t.iter().find(|x| !x.hidden && x.visibility_key == key).map(|x| kept(x, &cur, all))) else { return; };
    if all {
        i18n::style::set_tray_all(false);
        prefs::leave_all(&mut cur);
    }
    prefs::set_choice(&mut cur, key, !was);
    let _ = winrust_common::user_fs::write(shown_file(), prefs::durable_text(&cur));
    SHOWN.set(Some(cur));
    unsafe { second::invalidate(); }
}

pub(crate) fn choice_rows(shown: &[String], all: bool) -> Vec<(String, String, bool)> {
    TAPPS.with_borrow(|t| t.iter().filter(|x| !x.hidden).enumerate().map(|(i, x)| {
        let tip = x.tip.lines().next().unwrap_or("").trim();
        let name = if tip.is_empty() { x.key.as_str() } else { tip };
        let duplicate = t.iter().filter(|y| !y.hidden).filter(|y| {
            let tip = y.tip.lines().next().unwrap_or("").trim();
            (if tip.is_empty() { y.key.as_str() } else { tip }) == name
        }).count() > 1;
        let label = if duplicate || name.is_empty() { format!("{name} ({})", i + 1) } else { name.to_owned() };
        (x.visibility_key.clone(), label, kept(x, shown, all))
    }).collect())
}

pub(crate) fn choices() -> Vec<(String, String, bool)> {
    let all = show_all_icons();
    SHOWN.with_borrow(|s| choice_rows(s.as_deref().unwrap_or_default(), all))
}
