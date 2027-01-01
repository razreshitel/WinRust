//! Shared Topbar settings formats.
use crate::t;
use std::path::PathBuf;

pub const SETTINGS_ACTION_MESSAGE: &str = "WinRustTopbarSettingsAction";
pub const SETTINGS_CHANGED_MESSAGE: &str = "WinRustTopbarPreferencesChanged";
pub const PREFERENCE_MESSAGE: &str = "WinRustTopbarSetPreference";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum RuntimePreference { Attention = 1, OwnMonitor = 2, DragPreviews = 3, NoTrayLine = 4 }

impl RuntimePreference {
    pub const ALL: [Self; 4] = [Self::Attention, Self::OwnMonitor, Self::DragPreviews, Self::NoTrayLine];
    pub fn from_id(id: usize) -> Option<Self> { Self::ALL.into_iter().find(|&p| p as usize == id) }
    // Closed catalog: a new runtime preference requires an explicit bound, storage and apply effect.
    pub fn max_value(self) -> u32 { match self {
        Self::Attention | Self::OwnMonitor => 2,
        Self::DragPreviews | Self::NoTrayLine => 1,
    } }
    pub fn accepts(self, value: u32) -> bool { value <= self.max_value() }
    pub fn file_name(self) -> Option<&'static str> { match self {
        Self::Attention => Some("topbar-attention.txt"),
        Self::OwnMonitor => Some("topbar-own-monitor.txt"),
        Self::NoTrayLine => Some("topbar-no-tray-line.txt"),
        Self::DragPreviews => None,
    } }
    pub fn modern_flag(id: u8) -> Option<Self> { match id { 110 => Some(Self::NoTrayLine), _ => None } }
    pub fn property(self) -> &'static str { match self {
        Self::Attention => "WinRust.Topbar.AttentionMode",
        Self::OwnMonitor => "WinRust.Topbar.OwnMonitor",
        Self::DragPreviews => "WinRust.Topbar.DragPreviews",
        Self::NoTrayLine => "WinRust.Topbar.NoTrayLine",
    } }
    pub fn decode(self, raw: usize) -> Option<u32> {
        let value = u32::try_from(raw.checked_sub(1)?).ok()?;
        self.accepts(value).then_some(value)
    }
}

pub fn monitor_windows_label() -> &'static str {
    t!("Окна на панелях мониторов", "Windows on monitor bars", ja: "各モニターのタスクバーのウィンドウ", pt: "Janelas nas barras dos monitores", zh: "显示器任务栏中的窗口", cs: "Okna na lištách monitorů", es: "Ventanas en las barras de los monitores", de: "Fenster auf Monitorleisten", fr: "Fenêtres sur les barres des écrans", tr: "Monitör çubuklarında pencereler", tw: "顯示器工作列中的視窗", ko: "모니터 작업 표시줄의 창", uk: "Вікна на панелях моніторів", ar: "النوافذ على أشرطة الشاشات", pl: "Okna na paskach monitorów")
}

pub fn monitor_windows_modes() -> [&'static str; 3] {
    [
        t!("Все окна на каждой панели", "All windows on every bar", ja: "各バーにすべてのウィンドウ", pt: "Todas as janelas em cada barra", zh: "每个任务栏显示所有窗口", cs: "Všechna okna na každé liště", es: "Todas las ventanas en cada barra", de: "Alle Fenster auf jeder Leiste", fr: "Toutes les fenêtres sur chaque barre", tr: "Her çubukta tüm pencereler", tw: "每個工作列顯示所有視窗", ko: "모든 작업 표시줄에 모든 창", uk: "Усі вікна на кожній панелі", ar: "كل النوافذ على كل شريط", pl: "Wszystkie okna na każdym pasku"),
        t!("Только окна своего монитора", "Only this monitor's windows", ja: "各モニターのウィンドウのみ", pt: "Só as janelas do próprio monitor", zh: "仅本显示器窗口", cs: "Pouze okna vlastního monitoru", es: "Solo ventanas de su monitor", de: "Nur Fenster des eigenen Monitors", fr: "Uniquement les fenêtres de son écran", tr: "Yalnızca kendi monitörünün pencereleri", tw: "僅本顯示器視窗", ko: "해당 모니터의 창만", uk: "Лише вікна свого монітора", ar: "نوافذ الشاشة الخاصة فقط", pl: "Tylko okna własnego monitora"),
        t!("На основной все, на остальных свои", "All on main, local on others", ja: "メインにすべて、他は各モニターのみ", pt: "Todas na principal, locais nas demais", zh: "主任务栏显示全部，其他仅本屏", cs: "Na hlavní všechna, na ostatních místní", es: "Todas en la principal, locales en las demás", de: "Alle auf Hauptleiste, sonst eigene", fr: "Toutes sur la principale, locales ailleurs", tr: "Ana çubukta tümü, diğerlerinde yerel", tw: "主工作列顯示全部，其他僅本螢幕", ko: "기본에는 모든 창, 나머지는 해당 창만", uk: "На основній усі, на інших свої", ar: "الكل على الرئيسية، والمحلية على الأخرى", pl: "Wszystkie na głównym, lokalne na innych"),
    ]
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
            for v in 0..=p.max_value() {
                assert_eq!(preference_request(p as usize, v as isize), Some((p, v)));
                assert_eq!(p.decode(v as usize + 1), Some(v));
            }
            assert_eq!(p.decode(0), None);
            assert_eq!(p.decode(usize::MAX), None);
            assert_eq!(preference_request(p as usize, -1), None);
        }
        assert_eq!(preference_request(0, 0), None);
        assert_eq!(preference_request(5, 0), None);
        assert_eq!(preference_request(NoTrayLine as usize, 1), Some((NoTrayLine, 1)));
        assert_eq!(preference_request(NoTrayLine as usize, 2), None);
        assert_eq!(preference_request(OwnMonitor as usize, 2), Some((OwnMonitor, 2)));
        assert_eq!(preference_request(OwnMonitor as usize, 3), None);
        assert_eq!(OwnMonitor.decode(3), Some(2));
        assert_eq!(OwnMonitor.decode(4), None);
        assert_eq!(preference_request(DragPreviews as usize, 2), None);
    }
    #[test]
    fn runtime_catalog_is_closed_and_unambiguous() {
        let properties: std::collections::BTreeSet<_> = RuntimePreference::ALL.into_iter().map(RuntimePreference::property).collect();
        let files: std::collections::BTreeSet<_> = RuntimePreference::ALL.into_iter().filter_map(RuntimePreference::file_name).collect();
        assert_eq!(properties.len(), RuntimePreference::ALL.len());
        assert_eq!(files.len(), 3);
        assert_eq!(RuntimePreference::DragPreviews.file_name(), None);
        assert_eq!(RuntimePreference::modern_flag(110), Some(RuntimePreference::NoTrayLine));
        assert!((0..=u8::MAX).filter(|&id| id != 110).all(|id| RuntimePreference::modern_flag(id).is_none()));
        for p in RuntimePreference::ALL { assert!(!p.accepts(p.max_value() + 1)); }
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
