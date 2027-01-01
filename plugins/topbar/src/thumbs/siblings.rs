//! Preview window-to-button pairing, split-mode sibling runs, and initial selection helpers.

use super::*;

pub(super) fn single_button_pairs(btn: i32) -> Vec<(HWND, i32)> {
    if btn <= 0 {
        return Vec::new();
    }
    BTNS.with_borrow(|b| {
        b.get(btn as usize)
            .map(|item| item.wins.iter().copied().map(|w| (w, btn)).collect())
            .unwrap_or_default()
    })
}

pub(super) fn pair_with_button(wins: Vec<HWND>, btn: i32) -> Vec<(HWND, i32)> {
    wins.into_iter().map(|w| (w, btn)).collect()
}

/// Filters live windows while keeping each window paired with its taskbar button and sorted in seen order.
pub(super) fn prepare_preview_pairs(mut pairs: Vec<(HWND, i32)>, is_alive: impl Fn(HWND) -> bool) -> Vec<(HWND, i32)> {
    let mut seen = std::collections::HashSet::new();
    pairs.retain(|&(w, _)| is_alive(w) && seen.insert(w));
    crate::buttons::in_seen_order_pairs(&mut pairs);
    pairs
}

/// Whether `hot` is still a button the open preview stands for: its own button or any button in its
/// split-mode sibling run.
pub(super) fn holds_hot(btns: &[i32], pv_btn: i32, hot: i32) -> bool {
    hot != NONE && (hot == pv_btn || btns.contains(&hot))
}

/// Initial highlighted card on open: only pre-highlight in multi-button split runs where multiple buttons
/// share the popup; classic single-button previews start with no card highlighted until hovered.
pub(super) fn initial_preview_sel(btns: &[i32], hovered_btn: i32) -> Option<usize> {
    if btns.iter().any(|&b| b != hovered_btn) {
        btns.iter().position(|&b| b == hovered_btn)
    } else {
        None
    }
}

fn sibling_span(row: &[usize], btn: usize, id: impl Fn(usize) -> Option<String>) -> Option<std::ops::RangeInclusive<usize>> {
    let idx = row.iter().position(|&i| i == btn)?;
    let Some(my) = id(btn) else { return Some(idx..=idx); };
    let (mut lo, mut hi) = (idx, idx);
    while lo > 0 && id(row[lo - 1]).as_deref() == Some(my.as_str()) { lo -= 1; }
    while hi + 1 < row.len() && id(row[hi + 1]).as_deref() == Some(my.as_str()) { hi += 1; }
    Some(lo..=hi)
}

pub(super) unsafe fn sibling_group(btn: i32, bar_mon: Option<HWND>) -> Vec<(HWND, i32)> {
    if btn <= 0 { return Vec::new(); }
    let row = bar_mon.map_or_else(|| (0..primary_n()).collect(), |bar| crate::second::app_button_indices(bar));
    let target_mon = bar_mon.map(|bar| crate::second::monitor_of(bar).unwrap_or_else(|| MonitorFromWindow(bar, MONITOR_DEFAULTTONEAREST)));
    let on_mon = |w: HWND| target_mon.is_none_or(|mon| MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) == mon);
    let btn_wins: Vec<Vec<HWND>> = BTNS.with_borrow(|b| b.iter().map(|item| {
        if bar_mon.is_some() && opt(Opt::OwnMonitor) != 0 && item.mon == 0 { Vec::new() } else { item.wins.clone() }
    }).collect());
    let id = |i: usize| -> Option<String> {
        let w = btn_wins.get(i)?.first().copied()?;
        group_key(&exe_of(w), &win_meta(w).0)
    };
    let Some(span) = sibling_span(&row, btn as usize, id) else { return Vec::new(); };
    let mut pairs = Vec::new();
    for i in span {
        let index = row[i];
        if let Some(windows) = btn_wins.get(index) {
            for &w in windows {
                if on_mon(w) { pairs.push((w, index as i32)); }
            }
        }
    }
    pairs
}

#[test]
fn sibling_spans_follow_visible_rows() {
    let id = |i| match i { 1 | 2 | 4 | 5 => Some("app".into()), 3 => Some("other".into()), _ => None };
    assert_eq!(sibling_span(&[0, 1, 2], 2, id), Some(1..=2));
    assert_eq!(sibling_span(&[0, 4, 5], 4, id), Some(1..=2));
    assert_eq!(sibling_span(&[0, 4, 3, 5], 4, id), Some(1..=1));
    assert_eq!(sibling_span(&[0, 1, 2], 4, id), None);
}
