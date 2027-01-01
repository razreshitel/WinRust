use super::super::*;
use std::cell::RefCell;

const FILE: &str = "topbar-attention-apps.txt";
const TEMPLATE: &str = "# One exe name or full path per line. Empty allows all apps.\n# Discord.exe\n# Telegram.exe\n";
thread_local! { static APPS: RefCell<Option<Vec<String>>> = const { RefCell::new(None) }; }

fn normalized(s: &str) -> String {
    s.trim().trim_start_matches('\u{feff}').trim().trim_matches('"').replace('/', "\\").to_lowercase()
}
fn parse(text: &str) -> Vec<String> {
    let mut list: Vec<String> = text.lines().map(normalized).filter(|s| !s.starts_with('#') && s.ends_with(".exe") && s.rsplit('\\').next().is_some_and(|n| n.len() > 4) && !s.contains('*') && !s.contains('?')).collect();
    list.sort(); list.dedup(); list
}
fn read() -> Vec<String> {
    parse(&std::fs::read_to_string(appdata_file(FILE)).unwrap_or_default())
}
pub(crate) fn reload() -> bool {
    let next = read();
    APPS.with_borrow_mut(|old| {
        let changed = old.as_ref() != Some(&next);
        *old = Some(next);
        changed
    })
}
fn permits(enabled: bool, list: &[String], exe: &str) -> bool {
    if !enabled || list.is_empty() { return true; }
    let exe = normalized(exe);
    !exe.is_empty() && list.iter().any(|entry| {
        if entry.contains('\\') { entry == &exe } else { exe.rsplit('\\').next() == Some(entry.as_str()) }
    })
}
pub(crate) fn allowed(w: HWND) -> bool {
    if opt(Opt::AttentionAllowlist) == 0 { return true; }
    APPS.with_borrow_mut(|apps| {
        let list = apps.get_or_insert_with(read);
        list.is_empty() || permits(true, list, &unsafe { exe_of(w) })
    })
}
pub(crate) fn visible_flash(raw: &[HWND], permit: impl Fn(HWND) -> bool) -> Vec<HWND> {
    raw.iter().copied().filter(|&w| permit(w)).collect()
}
pub(crate) unsafe fn edit() {
    let file = appdata_file(FILE);
    if !file.is_file() { let _ = winrust_common::user_fs::write(&file, TEMPLATE); }
    let notepad = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join(r"System32\notepad.exe");
    i18n::launch::executable_args(&notepad, &[&file.to_string_lossy()]);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn list_matches_exe_and_full_path() {
        let list = parse("\u{feff}# comment\r\n Discord.EXE \r\n\"C:/Apps/Telegram.exe\"\r\n# ignored.exe\n*.exe\ninvalid\n");
        assert_eq!(list.len(), 2);
        assert!(permits(true, &list, r"C:\Users\Me\Discord\DISCORD.exe"));
        assert!(permits(true, &list, r"c:\apps\telegram.EXE"));
        assert!(!permits(true, &list, r"D:\Other\Telegram.exe"));
        assert!(!permits(true, &list, "notdiscord.exe"));
        assert!(!permits(true, &list, ""));
    }
    #[test]
    fn unrestricted_and_empty_fail_open() {
        let list = parse("Discord.exe\nTelegram.exe");
        assert!(permits(false, &list, "unity.exe"));
        assert!(permits(false, &list, ""));
        assert!(permits(true, &parse("# comment\ninvalid\n*.exe"), "unity.exe"));
        assert!(!super::super::Mode::Off.lit(true));
    }
    #[test]
    fn raw_attention_survives_filter_changes() {
        let raw = [1 as HWND, 2 as HWND, 3 as HWND];
        assert_eq!(visible_flash(&raw, |w| w == 2 as HWND), [2 as HWND]);
        assert_eq!(visible_flash(&raw, |_| true), raw);
    }
}
