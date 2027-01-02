//! Preview drag and slide.

use super::*;
use super::preview_click::finish_drag;
use super::drag_clip::ClipThumb;
use super::preview_state::{begin_drag, DRAG_CARD, PV, PV_AWAY, PV_HOLD, PreviewHold, PvState};

pub(super) const DRAG_TIMER: usize = 0xD6A6;

#[derive(Clone, Copy)]
enum Settlement { Return, Commit(usize, usize) }

struct Visual {
    current: Vec<RECT>,
    targets: Vec<RECT>,
    source: usize,
    slot: usize,
    settle: Option<Settlement>,
    clips: Vec<Vec<Option<ClipThumb>>>,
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
    if windows > 1 && i18n::user_prefs::drag_previews() {
        DOWN.set(left_down());
        SetTimer(hwnd, DRAG_TIMER, 16, None);
    }
}

pub(super) unsafe fn down(hwnd: HWND, x: i32, y: i32) {
    // Finish pending slide.
    if VISUAL.with_borrow(|v| v.as_ref().is_some_and(|v| v.settle.is_some())) { advance(hwnd, true); }
    DOWN.set(true);
    LATE_UP.set(false);
    begin_drag(hwnd, x, y);
}

pub(super) fn up() -> bool {
    DOWN.set(false);
    LATE_UP.take()
}

unsafe fn visual(p: &PvState, source: usize) -> Option<Visual> {
    let mut clips = Vec::with_capacity(p.cards.len());
    for (k, card) in p.cards.iter().enumerate() {
        let mut group = Vec::new();
        for (j, thumb) in p.thumbs.get(k).into_iter().flatten().enumerate() {
            let clip = if let Some(thumb) = thumb {
                let w = match card {
                    super::preview_state::PreviewCard::Window(w) => *w,
                    super::preview_state::PreviewCard::Group { members, .. } => members.get(j)?.0,
                };
                Some(ClipThumb::new(thumb, w)?)
            } else { None };
            group.push(clip);
        }
        clips.push(group);
    }
    Some(Visual { current: p.rects.clone(), targets: p.rects.clone(), source, slot: source, settle: None, clips })
}

unsafe fn restore_visual(p: &mut PvState, v: &mut Visual) -> bool {
    let mut ok = true;
    for (clips, thumbs) in v.clips.iter_mut().zip(&mut p.thumbs) {
        for (clip, thumb) in clips.iter_mut().zip(thumbs) {
            if let Some(clip) = clip { ok &= clip.restore(thumb); }
        }
    }
    ok
}

fn reorder<T>(items: &mut Vec<T>, from: usize, to: usize) {
    if from != to && from < items.len() && to < items.len() {
        let item = items.remove(from);
        items.insert(to, item);
    }
}

fn commit(p: &mut PvState, from: usize, to: usize) {
    reorder(&mut p.cards, from, to);
    reorder(&mut p.btns, from, to);
    reorder(&mut p.thumbs, from, to);
    reorder(&mut p.icons, from, to);
    reorder(&mut p.media, from, to);
    reorder(&mut p.tb, from, to);
    p.sel = Some(to);
    p.media_hot = None;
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
            if v.is_none() { *v = visual(p, source); }
            let Some(v) = v.as_mut() else { drag.cancelled = true; DRAG_CARD.set(Some(drag)); return; };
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

pub(super) unsafe fn settle(hwnd: HWND, movement: Option<(usize, usize)>) {
    PV.with_borrow(|p| {
        VISUAL.with_borrow_mut(|v| {
            if v.is_none() {
                let Some((source, _)) = movement else { return; };
                *v = visual(p, source);
            }
            let Some(v) = v.as_mut() else { return; };
            v.targets = movement.map_or_else(|| p.rects.clone(), |(from, to)| slots(&p.rects, from, to));
            v.settle = Some(movement.map_or(Settlement::Return, |(from, to)| Settlement::Commit(from, to)));
        });
    });
    InvalidateRect(hwnd, null(), 0);
}

unsafe fn advance(hwnd: HWND, immediate: bool) {
    let mut complete = None;
    let mut changed = false;
    let mut failed = false;
    let mut hide = false;
    let mut persist = None;
    PV.with_borrow_mut(|p| {
        VISUAL.with_borrow_mut(|slot| {
            let Some(v) = slot.as_mut() else { return; };
            let next: Vec<_> = v.current.iter().zip(&v.targets).map(|(&old, &target)| if immediate { target } else { ease_rect(old, target) }).collect();
            if next.len() != p.rects.len() || v.clips.len() != p.rects.len() || p.thumbs.len() != next.len() || v.source >= next.len() {
                failed = true;
            } else {
                'cards: for (k, (clips, thumbs)) in v.clips.iter_mut().zip(&mut p.thumbs).enumerate() {
                    if clips.len() != thumbs.len() { failed = true; break; }
                    let covers: Vec<_> = if k == v.source { vec![] } else {
                        next.iter().enumerate().filter(|(i, _)| *i > k && *i != v.source).map(|(_, r)| *r).chain(std::iter::once(next[v.source])).collect()
                    };
                    let dx = next[k].left - p.rects[k].left;
                    let dy = next[k].top - p.rects[k].top;
                    for (clip, thumb) in clips.iter_mut().zip(thumbs) {
                        if let (Some(clip), Some(thumb)) = (clip, thumb.as_mut()) {
                            let full = rect_shift(clip.base, dx, dy);
                            if !clip.apply(hwnd, thumb, full, &covers) {
                                failed = true;
                                break 'cards;
                            }
                        }
                    }
                }
            }
            if !failed {
                changed = v.current.iter().zip(&next).any(|(&a, &b)| !same_origin(a, b));
                v.current = next;
                if v.current.iter().zip(&v.targets).all(|(&a, &b)| same_origin(a, b)) && v.settle.is_some() {
                    for clip in v.clips.iter_mut().flatten().flatten() {
                        if !clip.clear_extras() { failed = true; }
                    }
                    if !failed { complete = v.settle.take(); }
                }
            }
            if failed {
                hide = !restore_visual(p, v);
                *slot = None;
                if let Some(mut drag) = DRAG_CARD.get() {
                    drag.cancelled = true;
                    DRAG_CARD.set(Some(drag));
                }
            }
        });
        if let Some(Settlement::Commit(from, to)) = complete {
            commit(p, from, to);
            persist = Some(p.cards.iter().filter_map(|c| c.window_hwnd()).collect::<Vec<_>>());
        }
    });
    if complete.is_some() {
        VISUAL.set(None);
        changed = true;
    }
    if let Some(wins) = persist { crate::buttons::order_previews(&wins); }
    if hide { hide_preview(); }
    else if changed || failed { InvalidateRect(hwnd, null(), 0); }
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
        advance(hwnd, false);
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
    advance(hwnd, false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::icons::Thumbnail;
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
    fn reorder_retains_parallel_resources() {
        let mut p = PvState::default();
        p.cards = (1..=3).map(|w| super::super::preview_state::PreviewCard::Window(w as HWND)).collect();
        p.btns = vec![10, 20, 30];
        p.thumbs = vec![vec![Some(Thumbnail { id: 100, destination: rect(260) })], vec![Some(Thumbnail { id: 200, destination: rect(0) })], vec![Some(Thumbnail { id: 300, destination: rect(130) })]];
        p.icons = vec![vec![], vec![], vec![]];
        p.media = vec![true, false, false];
        p.tb = vec![vec![], vec![], vec![]];
        p.rects = vec![rect(0), rect(130), rect(260)];
        commit(&mut p, 0, 2);
        assert_eq!(p.cards.iter().filter_map(|c| c.window_hwnd()).map(|w| w as usize).collect::<Vec<_>>(), [2, 3, 1]);
        assert_eq!(p.btns, [20, 30, 10]);
        assert_eq!(p.thumbs.iter().map(|v| v[0].as_ref().unwrap().id).collect::<Vec<_>>(), [200, 300, 100]);
        assert_eq!(p.thumbs.iter().map(|v| v[0].as_ref().unwrap().destination.left).collect::<Vec<_>>(), [0, 130, 260]);
        assert_eq!(p.media, [false, false, true]);
        assert_eq!(p.rects.iter().map(|r| r.left).collect::<Vec<_>>(), [0, 130, 260]);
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
