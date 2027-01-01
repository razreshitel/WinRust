//! Shared Topbar settings formats.
use std::path::PathBuf;

pub const SETTINGS_ACTION_MESSAGE: &str = "WinRustTopbarSettingsAction";
pub const SETTINGS_CHANGED_MESSAGE: &str = "WinRustTopbarPreferencesChanged";
pub const PREFERENCE_MESSAGE: &str = "WinRustTopbarSetPreference";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum RuntimePreference { Attention = 1, OwnMonitor = 2, DragPreviews = 3 }

impl RuntimePreference {
    pub const ALL: [Self; 3] = [Self::Attention, Self::OwnMonitor, Self::DragPreviews];
    pub fn from_id(id: usize) -> Option<Self> { Self::ALL.into_iter().find(|&p| p as usize == id) }
    pub fn accepts(self, value: u32) -> bool { value <= if self == Self::Attention { 2 } else { 1 } }
    pub fn property(self) -> &'static str { match self {
        Self::Attention => "WinRust.Topbar.AttentionMode",
        Self::OwnMonitor => "WinRust.Topbar.OwnMonitor",
        Self::DragPreviews => "WinRust.Topbar.DragPreviews",
    } }
    pub fn decode(self, raw: usize) -> Option<u32> {
        let value = u32::try_from(raw.checked_sub(1)?).ok()?;
        self.accepts(value).then_some(value)
    }
}

pub fn preference_request(id: usize, value: isize) -> Option<(RuntimePreference, u32)> {
    let p = RuntimePreference::from_id(id)?;
    let v = u32::try_from(value).ok()?;
    p.accepts(v).then_some((p, v))
}

pub const ACTION_TILE: usize = 1;
pub const ACTION_PIN_CLIPBOARD: usize = 2;
pub const ACTION_PIN_TOGGLE: usize = 3;
pub const ACTION_PIN_RESTORE_INPUT: usize = 4;
pub fn allowed_settings_action(action: usize) -> bool { matches!(action, ACTION_TILE | ACTION_PIN_CLIPBOARD | ACTION_PIN_TOGGLE | ACTION_PIN_RESTORE_INPUT) }

/// The program and its arguments of a command line; a program without quotes is the whole line.
pub fn parse_start_program(line: &str) -> Option<(String, String)> {
    let line = line.trim_start_matches('\u{FEFF}').lines().next()?.trim();
    let (exe, args) = match line.strip_prefix('"') {
        Some(rest) => rest.split_once('"')?,
        None => (line, ""),
    };
    (!exe.trim().is_empty()).then(|| (exe.trim().to_string(), args.trim().to_string()))
}

/// The command line for the picked `exe`. Open-Shell's StartMenu.exe only shows its menu when it is told to.
pub fn start_program_line(exe: &str) -> String {
    let open_shell = exe.rsplit(['\\', '/']).next().is_some_and(|n| n.eq_ignore_ascii_case("StartMenu.exe"));
    format!("\"{exe}\"{}", if open_shell { " -toggle" } else { "" })
}


pub fn claude_settings_path() -> Option<PathBuf> {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".claude")))?;
    Some(dir.join("settings.json"))
}

pub fn own_claude_hook(hook: &serde_json::Value) -> bool {
    let command = hook.get("command").and_then(serde_json::Value::as_str).unwrap_or("").to_ascii_lowercase();
    command.ends_with("/topbar.exe") && hook.get("args") == Some(&serde_json::json!(["--hook"]))
}

pub fn claude_hooks_installed() -> bool {
    let text = claude_settings_path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or(serde_json::Value::Null);
    v.pointer("/hooks/PermissionRequest").and_then(serde_json::Value::as_array).is_some_and(|g| g.iter().filter_map(|g| g.get("hooks")?.as_array()).flatten().any(own_claude_hook))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn runtime_preference_contract_rejects_invalid_values() {
        use RuntimePreference::*;
        for p in RuntimePreference::ALL {
            for v in 0..=if p == Attention { 2 } else { 1 } {
                assert_eq!(preference_request(p as usize, v as isize), Some((p, v)));
                assert_eq!(p.decode(v as usize + 1), Some(v));
            }
            assert_eq!(p.decode(0), None);
            assert_eq!(p.decode(usize::MAX), None);
            assert_eq!(preference_request(p as usize, -1), None);
        }
        assert_eq!(preference_request(0, 0), None);
        assert_eq!(preference_request(4, 0), None);
        assert_eq!(preference_request(OwnMonitor as usize, 2), None);
        assert_eq!(preference_request(DragPreviews as usize, 2), None);
    }
    #[test]
    fn settings_actions_are_narrow() {
        assert!((1..=4).all(allowed_settings_action));
        assert!(!allowed_settings_action(0) && !allowed_settings_action(5) && !allowed_settings_action(usize::MAX));
    }
    #[test]
    fn start_program_format_shared() {
        let path = r"C:\Program Files\Open-Shell\StartMenu.exe";
        assert_eq!(parse_start_program(&start_program_line(path)), Some((path.into(), "-toggle".into())));
        assert_eq!(parse_start_program(""), None);
    }
}
