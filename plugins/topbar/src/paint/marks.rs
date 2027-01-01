//! Layout of grouped running marks.

fn with_parity(value: i32, parity: i32, min: i32, max: i32) -> i32 {
    if value.rem_euclid(2) == parity { value }
    else if value < max { value + 1 }
    else if value > min { value - 1 }
    else { value }
}

fn group_mark_index(windows: usize, foreground: usize) -> usize {
    if windows <= 3 { foreground }
    else { (foreground * 2 + (windows - 1) / 2) / (windows - 1) }
}

fn shorten_group_dash(dash: i32, dot: i32) -> i32 {
    // Nearest centered width.
    let steps = ((dash * 7 - dot * 10 + 10).div_euclid(20)).max(1);
    (dot + steps * 2).min(dash)
}

pub(crate) fn group_mark_ranges(center2: i32, available: i32, windows: usize, foreground: Option<usize>, dot: i32, gap: i32, dash: i32) -> [Option<(i32, i32)>; 3] {
    let count = windows.min(3);
    let mut ranges = [None; 3];
    if count == 0 { return ranges; }

    let n = count as i32;
    let available = available.max(n);
    let max_dot = available / n;
    let mut dot = dot.clamp(1, max_dot);
    if n % 2 == 1 { dot = with_parity(dot, center2.rem_euclid(2), 1, max_dot); }
    let max_gap = if n > 1 { (available - n * dot) / (n - 1) } else { 0 };
    let mut gap = gap.clamp(0, max_gap);
    if n % 2 == 0 { gap = with_parity(gap, center2.rem_euclid(2), 0, max_gap); }
    let max_dash = available - (n - 1) * (dot + gap);
    let dash = with_parity(dash.clamp(dot, max_dash), dot.rem_euclid(2), dot, max_dash);
    let dash = if count > 1 { shorten_group_dash(dash, dot) } else { dash };
    let selected = foreground.filter(|&i| i < windows).map(|i| group_mark_index(windows, i));
    let span = n * dot + (n - 1) * gap + selected.map_or(0, |_| dash - dot);
    let mut x = (center2 - span).div_euclid(2);
    for (i, range) in ranges.iter_mut().take(count).enumerate() {
        let w = if selected == Some(i) { dash } else { dot };
        *range = Some((x, x + w));
        x += w + gap;
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inactive_groups_have_equal_centered_dots_and_cap_at_three() {
        for center2 in [40, 41] {
            for windows in 1..=8 {
                let ranges: Vec<_> = group_mark_ranges(center2, 36, windows, None, 4, 2, 18).into_iter().flatten().collect();
                assert_eq!(ranges.len(), windows.min(3));
                assert_eq!(ranges[0].0 + ranges.last().unwrap().1, center2);
                assert!(ranges.iter().all(|&(left, right)| right - left == ranges[0].1 - ranges[0].0));
                if ranges.len() == 2 { assert_eq!(ranges[0].1 + ranges[1].0, center2); }
                if ranges.len() == 3 { assert_eq!(ranges[1].0 + ranges[1].1, center2); }
            }
        }
        assert_eq!(group_mark_ranges(40, 36, 0, None, 4, 2, 18), [None; 3]);
    }

    #[test]
    fn foreground_expands_exactly_one_dot_without_moving_group_center() {
        for center2 in [40, 41] {
            for windows in 1..=8 {
                for foreground in 0..windows {
                    let ranges: Vec<_> = group_mark_ranges(center2, 36, windows, Some(foreground), 4, 2, 18).into_iter().flatten().collect();
                    assert_eq!(ranges.len(), windows.min(3));
                    assert_eq!(ranges[0].0 + ranges.last().unwrap().1, center2);
                    let selected = group_mark_index(windows, foreground);
                    let (left, right) = ranges[selected];
                    assert!(right - left >= if windows > 1 { 12 } else { 18 });
                    if ranges.len() > 1 {
                        assert!(ranges.iter().enumerate().all(|(i, &(l, r))| i == selected || r - l < right - left));
                    }
                }
            }
        }
    }

    #[test]
    fn selection_tracks_left_middle_and_right_preview_positions() {
        for (windows, indices) in [(2, vec![0, 1]), (3, vec![0, 1, 2]), (4, vec![0, 1, 1, 2]), (5, vec![0, 1, 1, 2, 2])] {
            for (foreground, expected) in indices.into_iter().enumerate() {
                let marks = group_mark_ranges(40, 36, windows, Some(foreground), 4, 2, 18);
                assert_eq!(marks.iter().position(|r| r.is_some_and(|(l, r)| r - l >= 12)), Some(expected));
                assert_eq!(marks[0].unwrap().0 + marks[windows.min(3) - 1].unwrap().1, 40);
            }
        }
    }

    #[test]
    fn grouped_dash_is_seventy_percent_at_nearest_centered_width() {
        for (old, dot, shortened) in [(6, 4, 6), (14, 4, 10), (18, 4, 12), (19, 5, 13), (24, 4, 16), (36, 8, 26)] {
            assert_eq!(shorten_group_dash(old, dot), shortened);
        }
        for dot in 1..=8 {
            for old in (dot..=48).step_by(2) {
                let shorter = shorten_group_dash(old, dot);
                assert_eq!(shorter % 2, dot % 2);
                assert!(shorter <= old);
                if old > dot { assert!(shorter > dot); }
                if old * 7 >= (dot + 2) * 10 { assert!((shorter * 10 - old * 7).abs() <= 10); }
            }
        }
        for center2 in [40, 41] {
            for count in [2, 3] {
                for fg in 0..count {
                    let marks = group_mark_ranges(center2, 66, count, Some(fg), 4, 2, 18);
                    let (l, r) = marks[fg].unwrap();
                    let inactive = group_mark_ranges(center2, 66, count, None, 4, 2, 18);
                    let (dl, dr) = inactive[0].unwrap();
                    let dot = dr - dl;
                    let old = with_parity(18, dot % 2, dot, 66);
                    assert_eq!(r - l, shorten_group_dash(old, dot));
                    assert_eq!(marks[0].unwrap().0 + marks[count - 1].unwrap().1, center2);
                    for i in 0..count {
                        if i != fg { let (l, r) = marks[i].unwrap(); assert_eq!(r - l, dot); }
                    }
                }
            }
        }
    }

    #[test]
    fn dpi_scaled_groups_fit_the_button_and_keep_their_center() {
        for scale in [100, 125, 150, 175, 200] {
            let px = |n| (n * scale + 50) / 100;
            let available = px(32) - px(4);
            for center2 in [80, 81] {
                for selected in [None, Some(0), Some(1), Some(2), Some(4), Some(99)] {
                    let ranges: Vec<_> = group_mark_ranges(center2, available, 5, selected, px(4), px(2), px(18)).into_iter().flatten().collect();
                    assert_eq!(ranges.len(), 3);
                    assert_eq!(ranges[0].0 + ranges[2].1, center2);
                    assert!(ranges[2].1 - ranges[0].0 <= available);
                    assert!(ranges.windows(2).all(|pair| pair[0].1 < pair[1].0));
                    if selected.is_none_or(|i| i >= 5) { assert_eq!(ranges[0].1 - ranges[0].0, ranges[2].1 - ranges[2].0); }
                }
            }
        }
    }
}
