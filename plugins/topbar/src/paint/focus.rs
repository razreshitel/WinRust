use windows_sys::Win32::Foundation::HWND;

pub(crate) fn active_button(wins: &[HWND], fg: HWND, away: bool) -> bool {
    !away && !fg.is_null() && wins.contains(&fg)
}

pub(crate) fn app_emphasis(active: bool, attention: bool, fade: f32) -> (f32, bool) {
    (if active { fade } else { 0.0 }, !active && attention)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_apps_clears_previous_highlight_immediately() {
        let discord = 1usize as HWND;
        let unity = [2usize as HWND, 3usize as HWND];
        let active = active_button(&[discord], discord, false);
        assert_eq!(app_emphasis(active, false, 0.5), (0.5, false));
        let stale = active_button(&unity, discord, false);
        assert_eq!(app_emphasis(stale, false, 1.0), (0.0, false));
    }

    #[test]
    fn flashing_background_app_only_gets_attention_dot() {
        let discord = 1usize as HWND;
        let unity = [2usize as HWND, 3usize as HWND];
        let active = active_button(&unity, discord, false);
        assert_eq!(app_emphasis(active, true, 1.0), (0.0, true));
        assert_eq!(app_emphasis(active_button(&[discord], discord, false), true, 1.0), (1.0, false));
    }

    #[test]
    fn only_a_local_matching_group_is_active() {
        let fg = 2usize as HWND;
        let group = [1usize as HWND, fg, 3usize as HWND];
        assert!(active_button(&group, fg, false));
        assert!(!active_button(&group, fg, true));
        assert!(!active_button(&[4usize as HWND], fg, false));
        assert!(!active_button(&[], fg, false));
        assert!(!active_button(&[std::ptr::null_mut()], std::ptr::null_mut(), false));
    }
}
