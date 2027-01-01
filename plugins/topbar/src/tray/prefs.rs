//! Tray icon preferences.

const SHOW: char = '+';
const HIDE: char = '-';
const ALL: &str = "*";

fn explicit(keys: &[String], id: &str) -> Option<(usize, bool)> {
    if id.is_empty() { return None; }
    keys.iter().enumerate().rev().find_map(|(i, k)| {
        let (found, shown) = if let Some(k) = k.strip_prefix(SHOW) { (k, true) }
            else if let Some(k) = k.strip_prefix(HIDE) { (k, false) }
            else { return None };
        (found == id).then_some((i, shown))
    })
}

/// Icon visibility rank.
pub(crate) fn rank(keys: &[String], exe: &str, id: &str, all: bool) -> Option<usize> {
    let choice = explicit(keys, id).or_else(|| id.split_once('\0').and_then(|(base, _)| explicit(keys, base)));
    if let Some((i, shown)) = choice {
        return (shown || all).then_some(i);
    }
    keys.iter().position(|k| (!exe.is_empty() && k == exe) || k == ALL).or_else(|| all.then_some(usize::MAX))
}

pub(crate) fn set_choice(keys: &mut Vec<String>, id: &str, shown: bool) {
    keys.retain(|k| k.strip_prefix(SHOW).or_else(|| k.strip_prefix(HIDE)) != Some(id));
    keys.push(format!("{}{id}", if shown { SHOW } else { HIDE }));
}

pub(super) fn leave_all(keys: &mut Vec<String>) {
    keys.retain(|k| !k.starts_with(HIDE) && k != ALL);
    keys.push(ALL.into());
}

/// Exclude session keys.
pub(crate) fn durable_text(keys: &[String]) -> String {
    keys.iter().filter(|k| !k.contains('\0')).cloned().collect::<Vec<_>>().join("\n")
}

pub(super) fn ordered(keys: &mut Vec<String>, order: Vec<String>) {
    for id in &order {
        keys.retain(|k| k.strip_prefix(SHOW).or_else(|| k.strip_prefix(HIDE)) != Some(id));
    }
    keys.splice(0..0, order.into_iter().map(|id| format!("{SHOW}{id}")));
}

pub(super) fn base_key(exe: &str, uid: u32, guid: [u8; 16]) -> String {
    if guid != [0; 16] { return format!("{:032x}", u128::from_be_bytes(guid)); }
    format!("{uid}:{exe}")
}

/// Decode registry GUID.
pub(super) fn guid_bytes(text: &str) -> Option<[u8; 16]> {
    let text = text.trim_matches(['{', '}']);
    let groups: Vec<_> = text.split('-').collect();
    if groups.iter().map(|x| x.len()).collect::<Vec<_>>() != [8, 4, 4, 4, 12] { return None; }
    let hex = groups.concat();
    let mut bytes = [0; 16];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    (bytes != [0; 16]).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    const EXE: &str = "aida64.exe";
    const PATH: &str = r"d:\tools\aida64.exe";

    #[test]
    fn legacy_defaults_allow_independent_sensor_choices() {
        let ids = [2622, 1312, 1311].map(|uid| base_key(PATH, uid, [0; 16]));
        let mut keys = vec![EXE.into(), "discord.exe".into()];
        assert!(ids.iter().all(|id| rank(&keys, EXE, id, false).is_some()));
        set_choice(&mut keys, &ids[0], false);
        assert!(rank(&keys, EXE, &ids[0], false).is_none());
        assert!(ids[1..].iter().all(|id| rank(&keys, EXE, id, false).is_some()));
        assert!(rank(&keys, "discord.exe", "7:discord.exe", false).is_some());
        let mut keys: Vec<String> = durable_text(&keys).lines().map(str::to_owned).collect();
        assert!(rank(&keys, EXE, &ids[0], false).is_none());
        set_choice(&mut keys, &ids[0], true);
        assert!(ids.iter().all(|id| rank(&keys, EXE, id, false).is_some()));
    }

    #[test]
    fn show_all_can_be_customized_without_hiding_others() {
        let mut keys = vec!["-2:a.exe".into(), "b.exe".into()];
        assert!(rank(&keys, "a.exe", "2:a.exe", true).is_some());
        leave_all(&mut keys);
        set_choice(&mut keys, "2:a.exe", false);
        assert!(rank(&keys, "a.exe", "2:a.exe", false).is_none());
        assert!(rank(&keys, "a.exe", "3:a.exe", false).is_some());
        assert!(rank(&keys, "new.exe", "5:new.exe", false).is_some());
    }

    #[test]
    fn ambiguous_handles_are_session_only_and_do_not_override_twins() {
        let mut keys = vec![EXE.into()];
        let first = "1:aida64.exe\0ab";
        let second = "1:aida64.exe\0cd";
        set_choice(&mut keys, first, false);
        assert!(rank(&keys, EXE, first, false).is_none());
        assert!(rank(&keys, EXE, second, false).is_some());
        assert_eq!(durable_text(&keys), EXE);
        set_choice(&mut keys, "1:aida64.exe", false);
        assert!(rank(&keys, EXE, second, false).is_none());
        set_choice(&mut keys, second, true);
        assert!(rank(&keys, EXE, second, false).is_some());
        assert!(rank(&keys, EXE, first, false).is_none());
    }

    #[test]
    fn guid_conversion_and_independent_order() {
        let guid = guid_bytes("{7820AE73-23E3-4229-82C1-E41CB67D5B9C}").unwrap();
        assert_eq!(base_key(PATH, 0, guid), "73ae2078e323294282c1e41cb67d5b9c");
        assert!(guid_bytes("{00000000-0000-0000-0000-000000000000}").is_none());
        assert!(guid_bytes("invalid").is_none());
        let intel = r"c:\intel\intelgraphicssoftware.exe";
        assert_ne!(base_key(intel, 1, [0; 16]), base_key(intel, 2, [0; 16]));
        let mut keys = vec![EXE.into(), "-3:a.exe".into()];
        ordered(&mut keys, vec!["2:a.exe".into(), "1:a.exe".into()]);
        assert_eq!(rank(&keys, EXE, "2:a.exe", false), Some(0));
        assert_eq!(rank(&keys, EXE, "1:a.exe", false), Some(1));
        assert!(rank(&keys, EXE, "3:a.exe", false).is_none());
    }
}
