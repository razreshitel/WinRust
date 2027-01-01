use super::super::*;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, LazyLock};
use std::time::{Duration, Instant};
use windows::UI::Notifications::{Management::UserNotificationListener, Management::UserNotificationListenerAccessStatus, NotificationKinds};

type Key = (u32, i64);
#[derive(Clone, Debug)]
pub(crate) struct Identity { pub(crate) id: u32, pub(crate) created: i64, pub(crate) app: String }

#[derive(Clone, Debug)]
struct App { aumid: String, paths: Vec<String> }
impl App {
    fn matches(&self, aumid: &str, exe: &str) -> bool {
        if !aumid.is_empty() { return self.aumid.eq_ignore_ascii_case(aumid); }
        !exe.is_empty() && self.paths.iter().any(|p| p.eq_ignore_ascii_case(exe))
    }
    unsafe fn window(&self, w: HWND) -> bool {
        !w.is_null() && self.matches(&apps::win_aumid(w), &exe_of(w))
    }
}
#[derive(Default)]
struct State { baseline: Option<HashSet<Key>>, pending: HashMap<Key, App> }
impl State {
    fn update(&mut self, notes: &[Identity], resolve: impl Fn(&str) -> App, active: impl Fn(&App) -> bool) -> bool {
        let next: HashSet<Key> = notes.iter().map(|n| (n.id, n.created)).collect();
        let mut changed = false;
        self.pending.retain(|k, _| { let keep = next.contains(k); changed |= !keep; keep });
        if let Some(old) = &self.baseline {
            for n in notes {
                let key = (n.id, n.created);
                if n.app.is_empty() || old.contains(&key) { continue; }
                let app = resolve(&n.app);
                if !active(&app) { self.pending.insert(key, app); changed = true; }
            }
        }
        self.baseline = Some(next);
        changed
    }
    fn clear(&mut self, pred: impl Fn(&Key, &App) -> bool) -> bool {
        let old = self.pending.len();
        self.pending.retain(|k, a| !pred(k, a));
        old != self.pending.len()
    }
}
static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::default()));
static BUSY: AtomicBool = AtomicBool::new(false);
static LAST: Mutex<Option<(Instant, crate::notif_state::Stamp)>> = Mutex::new(None);

pub(crate) fn enabled() -> bool { opt(Opt::AttentionToast) != 0 }
fn redraw() {
    let bar = BAR.load(Relaxed) as HWND;
    if !bar.is_null() { unsafe { PostMessageW(bar, ATTENTION_CHANGED, 0, 0); } }
}
pub(crate) fn reset() {
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = State::default();
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
    redraw();
}
pub(crate) fn observe(notes: &[Identity]) {
    if !enabled() { return; }
    let fresh_apps: HashSet<_> = {
        let state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        notes.iter().filter(|n| !n.app.is_empty() && state.baseline.as_ref().is_some_and(|seen| !seen.contains(&(n.id,n.created)))).map(|n| n.app.as_str()).collect()
    };
    let resolved: HashMap<_,_> = fresh_apps.into_iter().map(|a| (a, App { aumid: a.to_lowercase(), paths: crate::notif_activate::find_reg_exes(a) })).collect();
    if !enabled() { return; }
    let fg = unsafe { GetForegroundWindow() };
    let changed = STATE.lock().unwrap_or_else(|e| e.into_inner()).update(notes, |a| resolved.get(a).cloned().unwrap_or_else(|| App { aumid: a.to_lowercase(), paths: Vec::new() }), |a| unsafe { a.window(fg) });
    if changed { redraw(); }
}
pub(crate) fn access_denied() {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let changed = !state.pending.is_empty();
    *state = State::default();
    drop(state);
    if changed { redraw(); }
}
pub(crate) fn dismiss(id: u32) {
    if STATE.lock().unwrap_or_else(|e| e.into_inner()).clear(|k, _| k.0 == id) { redraw(); }
}
pub(crate) fn clear_all() {
    if STATE.lock().unwrap_or_else(|e| e.into_inner()).clear(|_, _| true) { redraw(); }
}
pub(crate) fn activated(w: HWND) {
    if !enabled() { return; }
    STATE.lock().unwrap_or_else(|e| e.into_inner()).clear(|_, a| unsafe { a.window(w) });
}
pub(crate) fn pending_for(w: HWND) -> bool {
    if !enabled() || !super::filter::allowed(w) { return false; }
    STATE.lock().unwrap_or_else(|e| e.into_inner()).pending.values().any(|a| unsafe { a.window(w) })
}
pub(crate) fn any_pending() -> bool {
    if !enabled() { return false; }
    BTNS.with_borrow(|b| b.iter().any(|b| b.wins.iter().any(|&w| pending_for(w))))
        || TAPPS.with_borrow(|t| t.iter().any(|t| pending_for(t.hwnd)))
}
pub(crate) fn metadata(n: &windows::UI::Notifications::UserNotification) -> Option<Identity> {
    Some(Identity { id: n.Id().ok()?, created: n.CreationTime().ok()?.UniversalTime,
        app: n.AppInfo().ok()?.AppUserModelId().ok()?.to_string() })
}
struct Guard;
impl Drop for Guard { fn drop(&mut self) { BUSY.store(false, Relaxed); } }

pub(crate) fn poll_metadata() {
    if !enabled() { return; }
    let stamp = crate::notif_state::stamp();
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, before)) = last.as_ref() {
            if at.elapsed() < Duration::from_secs(4) || (*before == stamp && at.elapsed() < Duration::from_secs(60)) { return; }
        }
        *last = Some((Instant::now(), stamp));
    }
    if BUSY.swap(true, Relaxed) { return; }
    let spawned = crate::shared::spawn(move || {
        let _guard = Guard;
        let _com = crate::notif_activate::com_guard(windows::Win32::System::Com::COINIT_MULTITHREADED);
        let Ok(l) = UserNotificationListener::Current() else { return };
        let Ok(access) = l.GetAccessStatus() else { return };
        if access != UserNotificationListenerAccessStatus::Allowed { access_denied(); return; }
        let Ok(all) = l.GetNotificationsAsync(NotificationKinds::Toast).and_then(|op| op.join()) else { return };
        let notes: Vec<_> = all.into_iter().filter_map(|n| metadata(&n)).collect();
        observe(&notes);
    });
    if !spawned { BUSY.store(false, Relaxed); }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn n(id: u32, app: &str) -> Identity { Identity { id, created: 1, app: app.into() } }
    fn app(a: &str) -> App { App { aumid: a.into(), paths: vec![r"c:\apps\telegram.exe".into()] } }
    #[test]
    fn exact_identity_or_registered_exe() {
        let a = app("TelegramDesktop.Identity");
        assert!(a.matches("telegramdesktop.identity", ""));
        assert!(a.matches("", r"C:\Apps\Telegram.exe"));
        assert!(!a.matches("Other.Identity", r"C:\Apps\Telegram.exe"));
        assert!(!a.matches("", r"D:\Fake\Telegram.exe"));
    }
    #[test]
    fn baseline_fresh_dismiss_and_activation() {
        let mut s = State::default();
        assert!(!s.update(&[n(1,"a")], app, |_|false));
        assert!(s.update(&[n(1,"a"), n(2,"b")], app, |_|false));
        assert_eq!(s.pending.len(),1);
        assert!(s.clear(|_,a| a.aumid=="b"));
        assert!(!s.update(&[n(2,"b"),n(3,"c")], app, |_|true));
        assert!(s.update(&[n(2,"b"),n(4,"d")], app, |_|false));
        assert!(s.update(&[n(2,"b")], app, |_|false));
        assert!(s.pending.is_empty());
    }
}
