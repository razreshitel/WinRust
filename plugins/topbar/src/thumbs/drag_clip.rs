use super::*;
use super::icons::Thumbnail;
use windows_sys::Win32::Graphics::Dwm::{DWM_TNP_OPACITY, DWM_TNP_RECTSOURCE};

fn bounds(r: RECT) -> [i32; 4] { [r.left, r.top, r.right, r.bottom] }
fn rect(a: [i32; 4]) -> RECT { RECT { left: a[0], top: a[1], right: a[2], bottom: a[3] } }
fn positive(r: RECT) -> bool { r.right > r.left && r.bottom > r.top }

fn visible_parts(r: RECT, cover: Option<RECT>) -> Vec<RECT> {
    if !positive(r) { return vec![]; }
    let Some(c) = cover else { return vec![r]; };
    let i = RECT { left: r.left.max(c.left), top: r.top.max(c.top), right: r.right.min(c.right), bottom: r.bottom.min(c.bottom) };
    if !positive(i) { return vec![r]; }
    [RECT { bottom: i.top, ..r }, RECT { top: i.bottom, ..r },
        RECT { top: i.top, bottom: i.bottom, right: i.left, ..r },
        RECT { top: i.top, bottom: i.bottom, left: i.right, ..r }]
        .into_iter().filter(|r| positive(*r)).collect()
}

fn source_crop(full: RECT, part: RECT, size: SIZE) -> RECT {
    let w = (full.right - full.left) as i64;
    let h = (full.bottom - full.top) as i64;
    let low = |a: i32, b: i32, n: i32, d: i64| ((a - b) as i64 * n as i64 / d) as i32;
    let high = |a: i32, b: i32, n: i32, d: i64| (((a - b) as i64 * n as i64 + d - 1) / d) as i32;
    RECT {
        left: low(part.left, full.left, size.cx, w), top: low(part.top, full.top, size.cy, h),
        right: high(part.right, full.left, size.cx, w), bottom: high(part.bottom, full.top, size.cy, h),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Piece { dest: [i32; 4], source: [i32; 4] }

fn split(full: RECT, covers: &[RECT], size: SIZE) -> Vec<Piece> {
    let mut parts = visible_parts(full, None);
    for &cover in covers { parts = parts.into_iter().flat_map(|r| visible_parts(r, Some(cover))).collect(); }
    parts.into_iter().map(|r| Piece { dest: bounds(r), source: bounds(source_crop(full, r, size)) }).collect()
}

unsafe fn update(id: isize, piece: Option<Piece>) -> bool {
    let p = piece.map_or_else(|| DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_VISIBLE, fVisible: 0, ..zeroed() }, |p| DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY | DWM_TNP_OPACITY,
        rcDestination: rect(p.dest), rcSource: rect(p.source), opacity: 255, fVisible: 1, fSourceClientAreaOnly: 0,
    });
    DwmUpdateThumbnailProperties(id, &p) >= 0
}

fn update_cached(last: &mut Option<Piece>, piece: Option<Piece>, call: impl FnOnce(Option<Piece>) -> bool) -> bool {
    if *last == piece { return true; }
    if !call(piece) { return false; }
    *last = piece;
    true
}

pub(super) struct ClipThumb {
    pub(super) base: RECT,
    source: HWND,
    size: SIZE,
    extras: Vec<isize>,
    last: Vec<Option<Piece>>,
}

impl ClipThumb {
    pub(super) unsafe fn new(thumb: &Thumbnail, source: HWND) -> Option<Self> {
        let mut size = SIZE { cx: 0, cy: 0 };
        if !positive(thumb.destination) || DwmQueryThumbnailSourceSize(thumb.id, &mut size) < 0 || size.cx <= 0 || size.cy <= 0 { return None; }
        let base = thumb.destination;
        let last = vec![split(base, &[], size).into_iter().next()];
        Some(Self { base, source, size, extras: vec![], last })
    }

    pub(super) unsafe fn apply(&mut self, host: HWND, thumb: &mut Thumbnail, full: RECT, covers: &[RECT]) -> bool {
        let pieces = split(full, covers, self.size);
        while self.extras.len() + 1 < pieces.len() {
            let mut id = 0;
            if DwmRegisterThumbnail(host, self.source, &mut id) != 0 { return false; }
            self.extras.push(id);
            self.last.push(None);
        }
        for (k, id) in std::iter::once(thumb.id).chain(self.extras.iter().copied()).enumerate() {
            let piece = pieces.get(k).copied();
            if !update_cached(&mut self.last[k], piece, |p| update(id, p)) { return false; }
        }
        // Logical destination, not crop.
        thumb.destination = full;
        true
    }

    pub(super) unsafe fn clear_extras(&mut self) -> bool {
        let mut ok = true;
        self.extras.retain(|&id| {
            update(id, None);
            let failed = DwmUnregisterThumbnail(id) < 0;
            ok &= !failed;
            failed
        });
        self.last.truncate(1);
        ok
    }

    pub(super) unsafe fn restore(&mut self, thumb: &mut Option<Thumbnail>) -> bool {
        let mut ok = self.clear_extras();
        if let Some(t) = thumb.as_mut() {
            let mut size = self.size;
            let _ = DwmQueryThumbnailSourceSize(t.id, &mut size);
            if size.cx <= 0 || size.cy <= 0 { size = self.size; }
            let piece = split(self.base, &[], size).into_iter().next();
            if update(t.id, piece) {
                t.destination = self.base;
            } else {
                update(t.id, None);
                ok &= DwmUnregisterThumbnail(t.id) >= 0;
                *thumb = None;
            }
        }
        ok
    }
}

impl Drop for ClipThumb {
    fn drop(&mut self) { unsafe { self.clear_extras(); } }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(a: RECT) -> i64 { (a.right - a.left) as i64 * (a.bottom - a.top) as i64 }
    fn intersects(a: RECT, b: RECT) -> bool { a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom }

    #[test]
    fn full_card_occlusion_has_disjoint_visible_pieces() {
        for dpi in [96, 120, 144, 192] {
            let s = |n: i32| n * dpi / 96;
            let full = rect([s(16), s(54), s(270), s(190)]);
            for cover in [rect([s(232), s(10), s(506), s(210)]), rect([s(8), s(10), s(100), s(210)]), rect([s(95), s(65), s(191), s(155)]), rect([s(20), s(105), s(300), s(215)])] {
                let pieces = visible_parts(full, Some(cover));
                let i = rect([full.left.max(cover.left), full.top.max(cover.top), full.right.min(cover.right), full.bottom.min(cover.bottom)]);
                assert_eq!(pieces.iter().map(|p| area(*p)).sum::<i64>(), area(full) - area(i));
                for (k, p) in pieces.iter().enumerate() {
                    assert!(!intersects(*p, cover));
                    assert!(pieces[..k].iter().all(|q| !intersects(*p, *q)));
                    assert!(p.left >= full.left && p.right <= full.right && p.top >= full.top && p.bottom <= full.bottom);
                }
            }
        }
    }

    #[test]
    fn failed_native_update_does_not_claim_new_geometry() {
        let full = rect([16, 54, 270, 190]);
        let size = SIZE { cx: 400, cy: 240 };
        let base = split(full, &[], size).pop();
        let cropped = split(full, &[rect([232, 10, 506, 210])], size).pop();
        let mut last = base;
        assert!(!update_cached(&mut last, cropped, |_| false));
        assert_eq!(last, base);
        assert!(update_cached(&mut last, cropped, |_| true));
        assert_eq!(last, cropped);
        assert!(!update_cached(&mut last, base, |_| false));
        assert_eq!(last, cropped);
        assert!(update_cached(&mut last, base, |_| true));
        assert_eq!(last, base);
        assert!(update_cached(&mut last, base, |_| panic!("unchanged geometry must not call DWM")));
    }

    #[test]
    fn scale_crop_preserves_source_bounds_and_full_restore() {
        let full = rect([16, 54, 270, 190]);
        let size = SIZE { cx: 400, cy: 240 };
        let parts = split(full, &[rect([95, 65, 191, 155])], size);
        assert_eq!(parts.len(), 4);
        for p in parts {
            assert!(positive(rect(p.source)));
            assert!(p.source[0] >= 0 && p.source[1] >= 0 && p.source[2] <= size.cx && p.source[3] <= size.cy);
            let d = p.dest;
            assert_eq!(p.source[0], ((d[0] - full.left) * size.cx) / (full.right - full.left));
        }
        assert_eq!(split(full, &[], size), vec![Piece { dest: bounds(full), source: [0, 0, 400, 240] }]);
        assert!(split(full, &[full], size).is_empty());
        assert_eq!(split(full, &[rect([270, 54, 300, 190])], size), split(full, &[], size));
    }

    #[test]
    fn higher_cards_do_not_leak_into_each_others_chrome() {
        let full = rect([0, 0, 300, 200]);
        let covers = [rect([30, 20, 120, 110]), rect([90, 60, 240, 150]), rect([200, 10, 290, 70])];
        let parts = split(full, &covers, SIZE { cx: 500, cy: 400 });
        for (k, p) in parts.iter().enumerate() {
            let dest = rect(p.dest);
            assert!(covers.iter().all(|c| !intersects(dest, *c)));
            assert!(parts[..k].iter().all(|q| !intersects(dest, rect(q.dest))));
        }
        let expected = (0..200).flat_map(|y| (0..300).map(move |x| (x, y))).filter(|&(x,y)| covers.iter().all(|c| x < c.left || x >= c.right || y < c.top || y >= c.bottom)).count();
        assert_eq!(parts.iter().map(|p| area(rect(p.dest))).sum::<i64>(), expected as i64);
    }
}
