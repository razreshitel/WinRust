//! Tray context session.
use super::*;

pub(super) const TIMER: usize = 0x5D72;
const OPEN_WAIT: u64 = 1500;
const CLOSE_WAIT: u64 = 100;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Poll { Keep, Clear, Dismiss }

#[derive(Clone, Copy, Default)]
struct Lifetime {
    until: u64,
    seen: bool,
    absent: Option<u64>,
}

impl Lifetime {
    fn step(&mut self, now: u64, visible: bool, outside: bool, own_fg: bool) -> Poll {
        if outside { return Poll::Dismiss; }
        if visible {
            self.seen = true;
            self.absent = None;
            return Poll::Keep;
        }
        if self.seen {
            let since = *self.absent.get_or_insert(now);
            return if now.saturating_sub(since) >= CLOSE_WAIT { Poll::Dismiss } else { Poll::Keep };
        }
        if now < self.until { Poll::Keep } else if own_fg { Poll::Clear } else { Poll::Dismiss }
    }
}

#[derive(Clone, Copy)]
struct Session {
    owner: HWND,
    pid: u32,
    tid: u32,
    helper: u32,
    helper_tid: u32,
    candidate: HWND,
    anchor: POINT,
    buttons: u8,
    life: Lifetime,
}

thread_local! {
    static SESSION: Cell<Option<Session>> = const { Cell::new(None) };
}

fn buttons() -> u8 {
    unsafe { u8::from(GetAsyncKeyState(VK_LBUTTON as i32) < 0) | (u8::from(GetAsyncKeyState(VK_RBUTTON as i32) < 0) << 1) }
}

pub(super) unsafe fn clear(flyout: HWND) {
    SESSION.set(None);
    KillTimer(flyout, TIMER);
}

pub(super) unsafe fn start(flyout: HWND, owner: HWND, lp: LPARAM) {
    clear(flyout);
    let mut pid = 0;
    let tid = GetWindowThreadProcessId(owner, &mut pid);
    if tid == 0 || pid == 0 { return; }
    let mut anchor = POINT { x: lp as i16 as i32, y: (lp >> 16) as i16 as i32 };
    if ClientToScreen(flyout, &mut anchor) == 0 { return; }
    SESSION.set(Some(Session { owner, pid, tid, helper: 0, helper_tid: 0, candidate: null_mut(), anchor,
        buttons: buttons(), life: Lifetime { until: now_ms().saturating_add(OPEN_WAIT), ..Lifetime::default() } }));
    if SetTimer(flyout, TIMER, 35, None) == 0 { SESSION.set(None); }
}

unsafe fn rect(w: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    (!w.is_null() && IsWindowVisible(w) != 0 && GetWindowRect(w, &mut r) != 0
        && r.right > r.left && r.bottom > r.top).then_some(r)
}

fn near(p: POINT, r: RECT, pad: i32) -> bool {
    p.x >= r.left.saturating_sub(pad) && p.x < r.right.saturating_add(pad)
        && p.y >= r.top.saturating_sub(pad) && p.y < r.bottom.saturating_add(pad)
}

unsafe fn class(w: HWND) -> String {
    let mut name = [0u16; 64];
    let len = GetClassNameW(w, name.as_mut_ptr(), name.len() as i32).max(0) as usize;
    String::from_utf16_lossy(&name[..len])
}

unsafe fn menu_like(w: HWND) -> bool {
    let style = GetWindowLongW(w, GWL_STYLE) as u32;
    let ex = GetWindowLongW(w, GWL_EXSTYLE) as u32;
    style & WS_POPUP != 0 && style & WS_CAPTION == 0 && ex & WS_EX_APPWINDOW == 0
        && (ex & (WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE) != 0 || !GetWindow(w, GW_OWNER).is_null())
}

unsafe fn menu_mode(tid: u32) -> bool {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..zeroed() };
    tid != 0 && GetGUIThreadInfo(tid, &mut info) != 0 && info.flags & (GUI_INMENUMODE | GUI_POPUPMENUMODE) != 0
}

pub(super) unsafe fn holding(window: HWND, pid: u32) -> bool {
    let Some(mut s) = SESSION.get() else { return false; };
    if pid == 0 { return false; }
    let tid = GetWindowThreadProcessId(window, null_mut());
    let plausible = rect(window).is_some_and(|r| near(s.anchor, r, sc(64)) && (class(window) == "#32768" || menu_like(window)));
    if plausible || menu_mode(tid) {
        s.helper = pid;
        s.helper_tid = tid;
        if plausible { s.candidate = window; }
        SESSION.set(Some(s));
    }
    true
}

struct Search {
    session: Session,
    cursor: POINT,
    count: usize,
    inside: bool,
    helper: u32,
    helper_tid: u32,
}

unsafe extern "system" fn scan(w: HWND, lp: LPARAM) -> i32 {
    let s = &mut *(lp as *mut Search);
    let Some(r) = rect(w) else { return 1; };
    let mut pid = 0;
    let tid = GetWindowThreadProcessId(w, &mut pid);
    if pid == 0 || (pid == std::process::id() && w != s.session.owner) { return 1; }
    let name = class(w);
    let known = pid == s.session.pid || pid == s.session.helper;
    let at = near(s.session.anchor, r, sc(64));
    let native = name == "#32768" && (known || at);
    let custom = name != "tooltips_class32" && known && menu_like(w)
        && r.right - r.left <= sc(900) && r.bottom - r.top <= sc(1000)
        && (w == s.session.candidate || at || GetWindow(w, GW_OWNER) == s.session.owner);
    if native || custom {
        s.count += 1;
        s.inside |= near(s.cursor, r, 0);
        if !known && native { s.helper = pid; s.helper_tid = tid; }
    }
    1
}

pub(super) unsafe fn poll(flyout: HWND) {
    let Some(mut session) = SESSION.get() else { KillTimer(flyout, TIMER); return; };
    if IsWindowVisible(flyout) == 0 { clear(flyout); return; }
    let mut cursor = POINT::default();
    if GetCursorPos(&mut cursor) == 0 { clear(flyout); return; }
    let mut search = Search { session, cursor, count: 0, inside: false, helper: 0, helper_tid: 0 };
    EnumWindows(Some(scan), &mut search as *mut Search as LPARAM);
    if search.helper != 0 {
        session.helper = search.helper;
        session.helper_tid = search.helper_tid;
    }
    let mode = menu_mode(session.tid) || menu_mode(session.helper_tid);
    let current = buttons();
    let clicked = current & !session.buttons != 0;
    session.buttons = current;
    let on_fly = rect(flyout).is_some_and(|r| near(cursor, r, 0));
    // Guard unknown native geometry.
    let outside = clicked && !on_fly && !search.inside && (search.count != 0 || !mode);
    let fg = GetForegroundWindow();
    let own = fg == flyout || fg == BAR.load(Relaxed) as HWND || second::is_bar(fg)
        || fg == HOST.get() || fg == TIPWND.get() || fg == thumbs::PVWND.get();
    match session.life.step(now_ms(), search.count != 0 || mode, outside, own) {
        Poll::Keep => SESSION.set(Some(session)),
        Poll::Clear => clear(flyout),
        Poll::Dismiss => super::fly_wnd::hide_tray_flyout(flyout),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_external_context_popup_lifetime() {
        const CHILD: &str = "WINRUST_CONTEXT_POPUP_TEST_CHILD";
        if let Some(dir) = std::env::var_os(CHILD).map(std::path::PathBuf::from) {
            unsafe {
                let owner = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, wide("STATIC").as_ptr(), null(),
                    WS_POPUP, -28000, -26000, 50, 50, null_mut(), null_mut(), GetModuleHandleW(null()), null());
                assert!(!owner.is_null());
                let menu = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, wide("STATIC").as_ptr(), null(),
                    WS_POPUP | WS_VISIBLE, -28000, -25000, 140, 100, owner, null_mut(), GetModuleHandleW(null()), null());
                assert!(!menu.is_null());
                std::fs::write(dir.join("ready"), format!("{} {}", owner as usize, menu as usize)).unwrap();
                for _ in 0..200 {
                    if dir.join("stop").exists() { break; }
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                DestroyWindow(menu);
                DestroyWindow(owner);
            }
            return;
        }
        let dir = std::env::temp_dir().join(format!("WinRust-context-popup-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["native_external_context_popup_lifetime", "--test-threads=1"])
            .env(CHILD, &dir).spawn().unwrap();
        let mut handles = None;
        for _ in 0..200 {
            if let Ok(text) = std::fs::read_to_string(dir.join("ready")) {
                let ids: Vec<_> = text.split_whitespace().filter_map(|s| s.parse::<usize>().ok()).collect();
                if ids.len() == 2 { handles = Some((ids[0] as HWND, ids[1] as HWND)); break; }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let detected = handles.and_then(|(owner, menu)| unsafe {
            let mut pid = 0;
            let tid = GetWindowThreadProcessId(owner, &mut pid);
            if pid == 0 || pid == std::process::id() || pid != child.id() { return None; }
            let r = rect(menu)?;
            let anchor = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
            let session = Session { owner, pid, tid, helper: 0, helper_tid: 0, candidate: null_mut(), anchor,
                buttons: 0, life: Lifetime { until: OPEN_WAIT, ..Lifetime::default() } };
            let mut search = Search { session, cursor: anchor, count: 0, inside: false, helper: 0, helper_tid: 0 };
            scan(menu, &mut search as *mut Search as LPARAM);
            Some(search)
        });
        std::fs::write(dir.join("stop"), "").unwrap();
        let status = child.wait().unwrap();
        let _ = std::fs::remove_file(dir.join("ready"));
        std::fs::remove_file(dir.join("stop")).unwrap();
        std::fs::remove_dir(dir).unwrap();
        assert!(status.success());
        let mut search = detected.expect("external popup not visible");
        assert_eq!(search.count, 1);
        assert!(search.inside);
        let mut life = search.session.life;
        assert_eq!(life.step(OPEN_WAIT + 1, true, false, false), Poll::Keep);
        let (_, menu) = handles.unwrap();
        search.count = 0;
        unsafe { scan(menu, &mut search as *mut Search as LPARAM); }
        assert_eq!(search.count, 0);
        assert_eq!(life.step(OPEN_WAIT + 2, false, false, false), Poll::Keep);
        assert_eq!(life.step(OPEN_WAIT + 2 + CLOSE_WAIT, false, false, false), Poll::Dismiss);
    }

    #[test]
    fn transient_foreground_does_not_consume_wait() {
        let mut life = Lifetime { until: 1500, ..Lifetime::default() };
        assert_eq!(life.step(20, false, false, false), Poll::Keep);
        assert_eq!(life.step(400, false, false, false), Poll::Keep);
        assert_eq!(life.step(800, true, false, false), Poll::Keep);
        assert_eq!(life.step(8000, true, false, false), Poll::Keep);
        assert_eq!(life.step(8020, false, false, false), Poll::Keep);
        assert_eq!(life.step(8050, true, false, false), Poll::Keep);
        assert_eq!(life.step(8300, false, false, false), Poll::Keep);
        assert_eq!(life.step(8400, false, false, false), Poll::Dismiss);
    }
    #[test]
    fn outside_or_absent_menu_dismisses_naturally() {
        let mut life = Lifetime { until: 1500, ..Lifetime::default() };
        assert_eq!(life.step(100, true, true, false), Poll::Dismiss);
        assert_eq!(life.step(1500, false, false, false), Poll::Dismiss);
        assert_eq!(life.step(1500, false, false, true), Poll::Clear);
    }
}
