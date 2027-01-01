//! Preview drag and slide.

use super::*;
use super::preview_click::finish_drag;
use super::preview_state::{begin_drag, DRAG_CARD, PV, PV_AWAY, PV_HOLD, PreviewCard, PreviewHold};
use super::preview_wnd::layout_cards;

pub(super) const DRAG_TIMER: usize = 0xD6A6;

type Layout = (Vec<PreviewCard>, Vec<i32>, i32);

struct Visual {
    current: Vec<RECT>,
    targets: Vec<RECT>,
    source: usize,
    slot: usize,
    settle: Option<Layout>,
}

thread_local! {
    static VISUAL: RefCell<Option<Visual>> = const { RefCell::new(None) };
    static DOWN: Cell<bool> = const { Cell::new(false) };
    static LATE_UP: Cell<bool> = const { Cell::new(false) };
}

fn rect_shift(r: RECT, dx: i32, dy: i32) -> RECT {
    RECT { left: r.left + dx, right: r.right + dx, top: r.top + dy, bottom: r.bottom + dy }
}

fn slots(rects: &[RECT], source: usize, target: usize) -> Vec<RECT> {
    let mut order: Vec<_> = (0..rects.len()).collect();
    order.remove(source);
    order.insert(target, source);
    let mut out = rects.to_vec();
    for (slot, &card) in order.iter().enumerate() {
        out[card] = rects[slot];
    }
    out
}

fn ease_axis(now: i32, target: i32) -> i32 {
    let d = target - now;
    if d == 0 { now } else { now + d.signum() * ((d.abs() + 2) / 3).max(1) }
}

fn ease_rect(now: RECT, target: RECT) -> RECT {
    rect_shift(now, ease_axis(now.left, target.left) - now.left, ease_axis(now.top, target.top) - now.top)
}

fn same_origin(a: RECT, b: RECT) -> bool { a.left == b.left && a.top == b.top }

pub(super) fn paint_rects() -> Option<(Vec<RECT>, usize)> {
    VISUAL.with_borrow(|v| v.as_ref().map(|v| (v.current.clone(), v.source)))
}

pub(super) fn in_motion() -> bool { VISUAL.with_borrow(Option::is_some) || DRAG_CARD.get().is_some() }

fn left_down() -> bool { unsafe { GetAsyncKeyState(VK_LBUTTON as i32) < 0 } }

pub(super) unsafe fn reset(hwnd: HWND) {
    KillTimer(hwnd, DRAG_TIMER);
    VISUAL.set(None);
    DRAG_CARD.set(None);
    DOWN.set(left_down());
    LATE_UP.set(false);
}

pub(super) unsafe fn arm(hwnd: HWND, windows: usize) {
    if windows > 1 && i18n::reg::get_dword(r"HKCU\Software\WinRust\Enhancements", "DragPreviews") == Some(1) {
        DOWN.set(left_down());
        SetTimer(hwnd, DRAG_TIMER, 16, None);
    }
}

pub(super) unsafe fn down(hwnd: HWND, x: i32, y: i32) {
    // Finish pending layout.
    let settle = VISUAL.with_borrow_mut(|v| v.as_mut().and_then(|v| v.settle.take()));
    if let Some((cards, btns, cx)) = settle { layout_cards(hwnd, cards, cx, btns); }
    DOWN.set(true);
    LATE_UP.set(false);
    begin_drag(hwnd, x, y);
}

pub(super) fn up() -> bool {
    DOWN.set(false);
    LATE_UP.take()
}

pub(super) unsafe fn point(x: i32, y: i32) {
    let Some(mut drag) = DRAG_CARD.get() else { return };
    let valid = drag.valid();
    drag.track(x, y, sc(4).max(1), valid);
    DRAG_CARD.set(Some(drag));
    if !drag.moved || drag.cancelled { return; }
    PV.with_borrow(|p| {
        let Some(source) = p.cards.iter().position(|c| c.window_hwnd() == Some(drag.source)) else { return; };
        let over = card_at(&p.rects, x, y).filter(|&k| p.cards[k].window_hwnd().is_some());
        VISUAL.with_borrow_mut(|v| {
            let v = v.get_or_insert_with(|| Visual { current: p.rects.clone(), targets: p.rects.clone(), source, slot: source, settle: None });
            v.slot = over.unwrap_or(v.slot);
            v.targets = slots(&p.rects, source, v.slot);
            let (dx, dy) = drag.displacement(x, y);
            let r = p.rects[source];
            let left = p.rects.iter().map(|r| r.left).min().unwrap_or(r.left);
            let right = p.rects.iter().map(|r| r.right).max().unwrap_or(r.right);
            let top = p.rects.iter().map(|r| r.top).min().unwrap_or(r.top);
            let bottom = p.rects.iter().map(|r| r.bottom).max().unwrap_or(r.bottom);
            v.targets[source] = rect_shift(r, dx.clamp(left - r.left, right - r.right), dy.clamp(top - r.top, bottom - r.bottom));
        });
    });
    SetCursor(LoadCursorW(null_mut(), IDC_SIZEALL));
}

pub(super) unsafe fn settle(hwnd: HWND, target: Option<usize>, order: Option<Layout>) {
    let has_visual = VISUAL.with_borrow(Option::is_some);
    if !has_visual {
        if let Some((cards, btns, cx)) = order { layout_cards(hwnd, cards, cx, btns); }
        return;
    }
    PV.with_borrow(|p| {
        VISUAL.with_borrow_mut(|v| {
            let Some(v) = v.as_mut() else { return; };
            v.targets = target.map_or_else(|| p.rects.clone(), |to| slots(&p.rects, v.source, to));
            v.settle = Some(order.unwrap_or_else(|| (p.cards.clone(), p.btns.clone(), p.cx)));
        });
    });
}

unsafe fn advance(hwnd: HWND) {
    let mut complete = None;
    let mut changed = false;
    PV.with_borrow_mut(|p| {
        VISUAL.with_borrow_mut(|v| {
            let Some(v) = v.as_mut() else { return; };
            if v.current.len() != p.rects.len() { return; }
            for k in 0..v.current.len() {
                let old = v.current[k];
                let next = ease_rect(old, v.targets[k]);
                if same_origin(old, next) { continue; }
                changed = true;
                v.current[k] = next;
                for thumb in p.thumbs.get_mut(k).into_iter().flatten().flatten() {
                    let dest = rect_shift(thumb.destination, next.left - old.left, next.top - old.top);
                    let props = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_RECTDESTINATION, rcDestination: dest, ..zeroed() };
                    if DwmUpdateThumbnailProperties(thumb.id, &props) >= 0 { thumb.destination = dest; }
                }
            }
            if v.current.iter().zip(&v.targets).all(|(&a, &b)| same_origin(a, b)) {
                complete = v.settle.take();
            }
        });
    });
    if changed { InvalidateRect(hwnd, null(), 0); }
    if let Some((cards, btns, cx)) = complete { layout_cards(hwnd, cards, cx, btns); }
}

pub(super) unsafe fn tick(hwnd: HWND) {
    if IsWindowVisible(hwnd) == 0 { return; }
    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    let hit = WindowFromPoint(pt);
    let over = hit == hwnd || IsChild(hwnd, hit) != 0;
    windows_sys::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
    if !over && DRAG_CARD.get().is_none() {
        DOWN.set(true);
        advance(hwnd);
        return;
    }
    let down_now = left_down();
    let was_down = DOWN.replace(down_now);
    if down_now && !was_down && over && PV_HOLD.get() != PreviewHold::WaitingRelease && DRAG_CARD.get().is_none() {
        down(hwnd, pt.x, pt.y);
    }
    if down_now && over && DRAG_CARD.get().is_some() {
        point(pt.x, pt.y);
        PV_AWAY.set(0);
    }
    if !down_now && was_down && DRAG_CARD.get().is_some() {
        if finish_drag(hwnd, pt.x, pt.y, over) { LATE_UP.set(true); }
    }
    advance(hwnd);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect(x: i32) -> RECT { RECT { left: x, right: x + 120, top: 0, bottom: 100 } }
    #[test]
    fn preview_slots_follow_drop_order() {
        let r = [rect(0), rect(130), rect(260)];
        let shifted = slots(&r, 0, 2);
        assert_eq!(shifted.iter().map(|r| r.left).collect::<Vec<_>>(), [260, 0, 130]);
        let shifted = slots(&r, 2, 0);
        assert_eq!(shifted.iter().map(|r| r.left).collect::<Vec<_>>(), [130, 260, 0]);
    }
    #[test]
    fn slide_converges_without_jumps_or_width_change() {
        for (start, end) in [(0, 260), (260, 0), (130, 131)] {
            let mut r = rect(start);
            let mut steps = 0;
            while r.left != end {
                let next = ease_rect(r, rect(end));
                assert!((end - next.left).abs() < (end - r.left).abs());
                assert_eq!(next.right - next.left, 120);
                r = next;
                steps += 1;
                assert!(steps <= 20);
            }
        }
    }
}
