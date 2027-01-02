//! Tray drag gestures.
use super::*;

pub(crate) const TIMER: usize = 0x5D71;
const MAX_HOLD: u64 = 120_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Zone { Bar, Overflow }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Target { zone: Zone, icon: Option<usize> }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action { None, Click, Reorder, Move }

fn decide(source: Zone, moved: bool, target: Option<Target>, same: bool) -> Action {
    match (moved, target) {
        (false, Some(t)) if t.zone == source && same => Action::Click,
        (true, Some(t)) if t.zone != source => Action::Move,
        (true, Some(t)) if source == Zone::Bar && t.icon.is_none() => Action::Move,
        (true, Some(t)) if t.icon.is_some() && !same => Action::Reorder,
        _ => Action::None,
    }
}

struct Press {
    src: HWND,
    zone: Zone,
    key: String,
    owner: (HWND, u32, [u8; 16], u32),
    at: POINT,
    threshold: i32,
    moved: bool,
    start: u64,
    ghost: HWND,
}

thread_local! {
    static PRESS: RefCell<Option<Press>> = const { RefCell::new(None) };
}

pub(crate) fn active() -> bool { PRESS.with_borrow(Option::is_some) }

pub(super) fn exposes_chevron() -> bool {
    PRESS.with_borrow(|p| p.as_ref().is_some_and(|p| p.zone == Zone::Bar && p.moved))
}

unsafe fn redraw_bar() {
    let bar = BAR.load(Relaxed) as HWND;
    if !bar.is_null() { InvalidateRect(bar, null(), 0); }
    second::invalidate();
}

fn owns(icon: &TIcon, press: &Press) -> bool {
    icon.visibility_key == press.key && (icon.hwnd, icon.uid, icon.guid, icon.pid) == press.owner
}

fn passed(start: POINT, now: POINT, threshold: i32) -> bool {
    start.x.abs_diff(now.x).max(start.y.abs_diff(now.y)) >= threshold.max(1) as u32
}

unsafe fn screen_at(src: HWND, lp: LPARAM) -> Option<POINT> {
    let mut pt = POINT { x: lp as i16 as i32, y: (lp >> 16) as i16 as i32 };
    (ClientToScreen(src, &mut pt) != 0).then_some(pt)
}

unsafe fn client_at(w: HWND, pt: POINT) -> Option<POINT> {
    let mut p = pt;
    let mut r = RECT::default();
    (!w.is_null() && IsWindowVisible(w) != 0 && ScreenToClient(w, &mut p) != 0 && GetClientRect(w, &mut r) != 0
        && p.x >= 0 && p.y >= 0 && p.x < r.right && p.y < r.bottom).then_some(p)
}

fn icon_at_bar(hit: i32) -> Option<usize> {
    let slot = usize::try_from(hit - TAPP).ok().filter(|s| (1..100).contains(s))?;
    bar_idx().get(slot - 1).copied()
}

pub(crate) unsafe fn begin_bar(src: HWND, hit: i32, lp: LPARAM) -> bool {
    icon_at_bar(hit).is_some_and(|i| begin(src, Zone::Bar, i, lp, sc(4)))
}

pub(crate) unsafe fn begin(src: HWND, zone: Zone, index: usize, lp: LPARAM, threshold: i32) -> bool {
    let Some(at) = screen_at(src, lp) else { return false; };
    let Some((key, owner)) = TAPPS.with_borrow(|icons| icons.get(index).map(|t|
        (t.visibility_key.clone(), (t.hwnd, t.uid, t.guid, t.pid)))) else { return false; };
    if let Some(old) = PRESS.take() { cleanup(old); }
    let press = Press { src, zone, key, owner, at, threshold, moved: false, start: now_ms(), ghost: null_mut() };
    PRESS.set(Some(press));
    SetCapture(src);
    if GetAsyncKeyState(VK_LBUTTON as i32) < 0 {
        SetTimer(src, TIMER, 16, None);
    }
    true
}

unsafe fn ghost_at(icon: HICON, pt: POINT) -> HWND {
    if icon.is_null() { return null_mut(); }
    let size = sc(24).clamp(16, 64);
    let dc = CreateCompatibleDC(null_mut());
    if dc.is_null() { return null_mut(); }
    let (bmp, bits) = back_buffer(dc, size, size, true);
    if bmp.is_null() || bits.is_null() {
        if !bmp.is_null() { DeleteObject(bmp); }
        DeleteDC(dc);
        return null_mut();
    }
    bits.write_bytes(0, (size * size) as usize);
    let old = SelectObject(dc, bmp);
    let drawn = crate::mac::draw_icon_temp(dc, icon, 0.0, 0.0, size as f32);
    GdiFlush();
    let mut w = null_mut();
    if drawn && std::slice::from_raw_parts(bits, (size * size) as usize).iter().any(|p| p >> 24 != 0) {
        w = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            wide("STATIC").as_ptr(), null(), WS_POPUP, 0, 0, size, size, null_mut(), null_mut(), GetModuleHandleW(null()), null());
        if !w.is_null() {
            let at = POINT { x: pt.x + 8, y: pt.y + 8 };
            let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 230, AlphaFormat: 1 };
            if UpdateLayeredWindow(w, null_mut(), &at, &SIZE { cx: size, cy: size }, dc, &POINT::default(), 0, &blend, ULW_ALPHA) == 0 {
                DestroyWindow(w);
                w = null_mut();
            } else {
                ShowWindow(w, SW_SHOWNOACTIVATE);
            }
        }
    }
    SelectObject(dc, old);
    DeleteObject(bmp);
    DeleteDC(dc);
    w
}

unsafe fn track_point(src: HWND, pt: POINT) -> bool {
    let Some((new_drag, ghost, icon)) = PRESS.with_borrow_mut(|state| {
        let p = state.as_mut().filter(|p| p.src == src)?;
        let new_drag = !p.moved && passed(p.at, pt, p.threshold);
        p.moved |= new_drag;
        let icon = if new_drag {
            TAPPS.with_borrow(|icons| icons.iter().find(|t| owns(t, p)).map_or(null_mut(), |t| t.icon))
        } else { null_mut() };
        Some((new_drag, p.ghost, icon))
    }) else { return false; };
    if new_drag {
        let w = ghost_at(icon, pt);
        let saved = PRESS.with_borrow_mut(|state| {
            if let Some(p) = state.as_mut().filter(|p| p.src == src) { p.ghost = w; true } else { false }
        });
        if !saved && !w.is_null() { DestroyWindow(w); }
        if exposes_chevron() { redraw_bar(); }
    } else if !ghost.is_null() {
        SetWindowPos(ghost, HWND_TOPMOST, pt.x + 8, pt.y + 8, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
    }
    true
}

pub(crate) unsafe fn track(src: HWND, lp: LPARAM) -> bool {
    PRESS.with_borrow(|p| p.as_ref().is_some_and(|p| p.src == src))
        && screen_at(src, lp).is_some_and(|pt| track_point(src, pt))
}

unsafe fn cleanup(p: Press) {
    KillTimer(p.src, TIMER);
    if !p.ghost.is_null() { DestroyWindow(p.ghost); }
    if GetCapture() == p.src { ReleaseCapture(); }
    if p.zone == Zone::Bar {
        crate::drop_target::bar_press(false);
        if p.moved { redraw_bar(); }
    }
}

pub(crate) unsafe fn cancel(src: HWND) {
    if PRESS.with_borrow(|p| p.as_ref().is_some_and(|p| p.src == src)) {
        if let Some(p) = PRESS.take() { cleanup(p); }
    }
}

unsafe fn bar_target(w: HWND, pt: POINT) -> Option<Target> {
    let p = client_at(w, pt)?;
    let h = if w == BAR.load(Relaxed) as HWND { hit(w, p.x, p.y) }
        else { crate::second::tray_drag_hit(w, p.x)? };
    if h == TAPP && chevron_shown() { Some(Target { zone: Zone::Bar, icon: None }) }
    else { icon_at_bar(h).map(|i| Target { zone: Zone::Bar, icon: Some(i) }) }
}

unsafe fn target(src: &Press, pt: POINT) -> Option<Target> {
    let fly = if src.zone == Zone::Overflow { src.src } else { TRAYFLY.get() };
    if let Some(p) = client_at(fly, pt) {
        let hidden = over_idx();
        let icon = crate::popups::overflow_icon_at(p, &hidden);
        return Some(Target { zone: Zone::Overflow, icon });
    }
    let main = BAR.load(Relaxed) as HWND;
    bar_target(main, pt).or_else(|| {
        second::bars().into_iter().find_map(|(w, _)| bar_target(w, pt))
    })
}

fn reorder_over(source: &str, target: usize) {
    let hidden = over_idx();
    TAPPS.with_borrow(|icons| {
        let Some(from) = hidden.iter().find_map(|&i| (icons[i].visibility_key == source).then_some(&icons[i].overflow_key)) else { return; };
        let Some(to) = icons.get(target).filter(|_| hidden.contains(&target)).map(|t| &t.overflow_key) else { return; };
        if from != to { drag_overflow(hidden.iter().map(|&i| icons[i].overflow_key.clone()), from, to); }
    });
}

unsafe fn finish_at(src: HWND, pt: POINT) {
    let Some(target) = PRESS.with_borrow(|state| state.as_ref().filter(|p| p.src == src).map(|p| target(p, pt))) else { return; };
    let Some(p) = PRESS.take() else { return; };
    let moved = p.moved || passed(p.at, pt, p.threshold);
    let source = if p.zone == Zone::Bar { bar_idx() } else { over_idx() };
    let info = TAPPS.with_borrow(|icons| source.iter().find_map(|&i| {
        let t = &icons[i];
        owns(t, &p).then_some((i, (t.hwnd, t.uid, t.cb, t.ver)))
    }));
    let key = p.key.clone();
    let zone = p.zone;
    cleanup(p);
    let Some((index, click)) = info else { return; };
    let action = decide(zone, moved, target, target.is_some_and(|t| t.icon == Some(index)));
    match (action, target) {
        (Action::Click, _) => tray_click(click, true),
        (Action::Reorder, Some(t)) if zone == Zone::Bar => {
            if let Some(other) = t.icon.and_then(|i| TAPPS.with_borrow(|icons| icons.get(i).map(|t| t.visibility_key.clone()))) {
                drag_shown(&key, &other);
            }
        }
        (Action::Reorder, Some(t)) => { if let Some(i) = t.icon { reorder_over(&key, i); } }
        (Action::Move, Some(t)) => {
            toggle_shown(&key);
            if t.zone == Zone::Bar && zone == Zone::Overflow {
                if let Some(other) = t.icon.and_then(|i| TAPPS.with_borrow(|icons| icons.get(i).map(|t| t.visibility_key.clone()))) {
                    drag_shown(&key, &other);
                }
            } else if t.zone == Zone::Overflow {
                if let Some(i) = t.icon { reorder_over(&key, i); }
            }
        }
        _ => {}
    }
    if matches!(action, Action::Move | Action::Reorder) {
        // Tests use independent windows.
        if !TRAYFLY.get().is_null() { fly_refresh(); }
        InvalidateRect(src, null(), 0);
        let bar = BAR.load(Relaxed) as HWND;
        if !bar.is_null() { InvalidateRect(bar, null(), 0); }
        second::invalidate();
    }
}

pub(crate) unsafe fn release(src: HWND, lp: LPARAM) {
    if let Some(pt) = screen_at(src, lp) { finish_at(src, pt); } else { cancel(src); }
}

pub(crate) unsafe fn poll(src: HWND) {
    let Some(start) = PRESS.with_borrow(|p| p.as_ref().filter(|p| p.src == src).map(|p| p.start)) else { KillTimer(src, TIMER); return; };
    if now_ms().saturating_sub(start) > MAX_HOLD || IsWindowVisible(src) == 0 || GetAsyncKeyState(VK_ESCAPE as i32) < 0 { cancel(src); return; }
    let mut pt = POINT::default();
    if GetCursorPos(&mut pt) == 0 { cancel(src); return; }
    if GetAsyncKeyState(VK_LBUTTON as i32) < 0 { track_point(src, pt); } else { finish_at(src, pt); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn captured_source_coordinates_reach_another_window() {
        unsafe {
            let make = |x, y| CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, wide("STATIC").as_ptr(), null(),
                WS_POPUP | WS_VISIBLE, x, y, 150, 100, null_mut(), null_mut(), GetModuleHandleW(null()), null());
            let (bar, popup) = (make(-28000, -26000), make(-28000, -26200));
            assert!(!bar.is_null() && !popup.is_null());
            let mut landing = POINT { x: 20, y: 30 };
            assert_ne!(ClientToScreen(popup, &mut landing), 0);
            let mut src = landing;
            assert_ne!(ScreenToClient(bar, &mut src), 0);
            let lp = ((src.x as u16 as usize) | ((src.y as u16 as usize) << 16)) as LPARAM;
            let screen = screen_at(bar, lp).unwrap();
            assert_eq!((screen.x, screen.y), (landing.x, landing.y));
            assert!(client_at(bar, screen).is_none());
            let decoded = client_at(popup, screen).unwrap();
            assert_eq!((decoded.x, decoded.y), (20, 30));
            DestroyWindow(bar);
            DestroyWindow(popup);
        }
    }

    #[test]
    fn first_hide_has_a_temporary_drop_slot() {
        let icon = TIcon {
            hwnd: null_mut(), uid: 7, guid: [0; 16], pid: 0, icon: null_mut(), cb: 0, ver: 0, hidden: false,
            standard_tip: false, tip: String::new(), key: "fixture.exe".into(),
            visibility_key: "7:fixture.exe".into(), overflow_key: "7:fixture.exe".into(),
        };
        let prior_icons = TAPPS.replace(vec![icon]);
        let prior_shown = SHOWN.replace(Some(vec!["fixture.exe".into()]));
        let prior_all = TEST_SHOW_ALL.get();
        let prior_press = PRESS.take();
        for all in [false, true] {
            TEST_SHOW_ALL.set(Some(all));
            let original = SHOWN.with_borrow(Clone::clone);
            assert!(!chevron_shown());
            assert_eq!(tray_count(), 1);
            let press = Press {
                src: null_mut(), zone: Zone::Bar, key: "7:fixture.exe".into(),
                owner: (null_mut(), 7, [0; 16], 0), at: POINT::default(), threshold: 4,
                moved: false, start: 0, ghost: null_mut(),
            };
            PRESS.set(Some(press));
            assert!(!chevron_shown());
            PRESS.with_borrow_mut(|p| p.as_mut().unwrap().moved = true);
            assert!(chevron_shown());
            assert_eq!(tray_count(), 2);
            assert!(over_idx().is_empty());
            assert_eq!(bar_idx(), [0]);
            assert_eq!(decide(Zone::Bar, true, Some(Target { zone: Zone::Bar, icon: None }), false), Action::Move);
            PRESS.take();
            assert!(!chevron_shown());
            assert_eq!(tray_count(), 1);
            assert_eq!(SHOWN.with_borrow(Clone::clone), original);
        }
        PRESS.set(prior_press);
        TEST_SHOW_ALL.set(prior_all);
        SHOWN.set(prior_shown);
        TAPPS.set(prior_icons);
    }

    #[test]
    fn native_first_hide_and_restore_cross_boundary() {
        const CHILD: &str = "WINRUST_TRAY_FIRST_HIDE_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["native_first_hide_and_restore_cross_boundary", "--test-threads=1"])
                .env(CHILD, "1").output().unwrap();
            let stdout = String::from_utf8_lossy(&result.stdout);
            assert!(result.status.success() && stdout.contains("1 passed"), "{stdout}");
            return;
        }
        unsafe {
            let make = |x, y, w, h| CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, wide("STATIC").as_ptr(), null(),
                WS_POPUP | WS_VISIBLE, x, y, w, h, null_mut(), null_mut(), GetModuleHandleW(null()), null());
            let (w, h) = if vert() { (85, 1000) } else { (1000, 85) };
            let (bar, popup) = (make(-28000, -26000, w, h), make(-28000, -25000, 330, 180));
            assert!(!bar.is_null() && !popup.is_null());
            let prior_bar = BAR.swap(bar as isize, Relaxed);
            let prior_fly = TRAYFLY.replace(null_mut());
            let app = TIcon {
                hwnd: popup, uid: 7, guid: [0; 16], pid: 0, icon: null_mut(), cb: 0, ver: 0, hidden: false,
                standard_tip: false, tip: String::new(), key: "fixture.exe".into(),
                visibility_key: "7:fixture.exe".into(), overflow_key: "7:fixture.exe".into(),
            };
            let icons = TAPPS.replace(vec![app]);
            let shown = SHOWN.replace(Some(vec!["fixture.exe".into()]));
            let all = TEST_SHOW_ALL.replace(Some(false));
            let path = std::env::temp_dir().join(format!("WinRust-first-hide-{}.txt", std::process::id()));
            let prior_file = super::super::order::TEST_SHOWN_FILE.replace(Some(path.clone()));
            let encode = |p: POINT| ((p.x as u16 as usize) | ((p.y as u16 as usize) << 16)) as LPARAM;
            let center = |r: RECT| POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
            let bar_slot = |slot| {
                let mut client = RECT::default();
                assert_ne!(GetClientRect(bar, &mut client), 0);
                let grid = side_titles().then(|| Rows::side(client.right, tray_count()));
                center(slot_bounds(client, client_layout(client).apps.0, slot, grid))
            };
            assert!(!chevron_shown());
            let first = bar_slot(0);
            assert!(begin_bar(bar, TAPP + 1, encode(first)));
            let moved = POINT { x: first.x + 15, y: first.y + 15 };
            assert!(track(bar, encode(moved)));
            assert!(chevron_shown());
            let arrow = bar_slot(0);
            assert_eq!(hit(bar, arrow.x, arrow.y), TAPP);
            assert!(!path.exists());
            release(bar, encode(arrow));
            assert_eq!(over_idx(), [0]);
            assert!(bar_idx().is_empty());
            assert!(std::fs::read_to_string(&path).unwrap().ends_with("-7:fixture.exe"));
            let from = center(overflow_icon_bounds(0, 1));
            assert!(begin(popup, Zone::Overflow, 0, encode(from), 4));
            let mut drop = bar_slot(0);
            assert_ne!(ClientToScreen(bar, &mut drop), 0);
            assert_ne!(ScreenToClient(popup, &mut drop), 0);
            assert!(track(popup, encode(drop)));
            release(popup, encode(drop));
            assert_eq!(bar_idx(), [0]);
            assert!(over_idx().is_empty());
            assert!(!chevron_shown());
            assert!(std::fs::read_to_string(&path).unwrap().ends_with("+7:fixture.exe"));
            super::super::order::TEST_SHOWN_FILE.set(prior_file);
            std::fs::remove_file(path).unwrap();
            TEST_SHOW_ALL.set(all);
            SHOWN.set(shown);
            TAPPS.set(icons);
            TRAYFLY.set(prior_fly);
            BAR.store(prior_bar, Relaxed);
            DestroyWindow(popup);
            DestroyWindow(bar);
        }
    }

    #[test]
    fn drag_direction_and_click_contract() {
        let bar = Target { zone: Zone::Bar, icon: Some(2) };
        let over = Target { zone: Zone::Overflow, icon: Some(3) };
        let arrow = Target { zone: Zone::Bar, icon: None };
        assert_eq!(decide(Zone::Bar, false, Some(bar), true), Action::Click);
        assert_eq!(decide(Zone::Overflow, false, Some(over), true), Action::Click);
        assert_eq!(decide(Zone::Overflow, false, Some(bar), false), Action::None);
        assert_eq!(decide(Zone::Bar, true, Some(over), false), Action::Move);
        assert_eq!(decide(Zone::Overflow, true, Some(bar), false), Action::Move);
        assert_eq!(decide(Zone::Bar, true, Some(arrow), false), Action::Move);
        assert_eq!(decide(Zone::Overflow, true, Some(arrow), false), Action::Move);
        assert_eq!(decide(Zone::Overflow, true, Some(over), false), Action::Reorder);
        assert_eq!(decide(Zone::Bar, true, Some(bar), false), Action::Reorder);
        assert_eq!(decide(Zone::Bar, true, Some(bar), true), Action::None);
        assert_eq!(decide(Zone::Overflow, true, None, false), Action::None);
        assert!(!passed(POINT { x: -100, y: -50 }, POINT { x: -97, y: -52 }, 4));
        assert!(passed(POINT { x: -100, y: -50 }, POINT { x: -104, y: -52 }, 4));
    }
}
