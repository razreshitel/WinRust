//! Saved look templates (themes.txt), shareable look codes, and bar settings reset.
use super::{
    AutoHide, Corners, Style, bar_opacity, broadcast, clear_tray_all, colors_text, parse_colors, read_colors, read_file,
    save_colors, set_align_left, set_alttab_per_monitor, set_autohide_mode, set_bar_opacity, style, windows_looks,
    set_bar_size, set_floating, set_icon_size, reset_side, set_start_left, set_style, try_set_corners, write_file,
};

/// A saved look (a "template"): the style, the user's colours and the bar's opacity. One per line of
/// %ProgramData%\WinRust\themes.txt: `name<TAB>style<TAB>opacity<TAB>bg=RRGGBB;text=RRGGBB;`.
#[derive(Clone, PartialEq, Debug)]
pub struct Theme {
    pub name: String,
    pub style: Style,
    pub colors: [u32; 8],
    pub opacity: u8,
}

impl Theme {
    pub(super) fn line(&self) -> String {
        format!("{}\t{}\t{}\t{}", self.name.replace(['\t', '\r', '\n'], " "), self.style.name(), self.opacity, colors_text(&self.colors, ";"))
    }
    pub(super) fn parse(l: &str) -> Option<Theme> {
        let mut f = l.trim_end_matches('\r').splitn(4, '\t');
        let name = f.next().filter(|n| !n.trim().is_empty())?.to_string();
        let style = Style::parse(f.next()?);
        let opacity = f.next()?.trim().parse::<u8>().ok()?.min(100);
        Some(Theme { name, style, colors: parse_colors(f.next().unwrap_or("")), opacity })
    }
    /// What is on screen now.
    pub fn current(name: &str) -> Theme {
        let colors = windows_looks::active().map_or_else(read_colors, |look| look.colors);
        Theme { name: name.into(), style: style(), colors, opacity: bar_opacity() }
    }
    /// Switches every WinRust window to this look.
    pub fn apply(&self) {
        set_bar_opacity(self.opacity);
        let _ = save_colors(self.colors);
        set_style(self.style);
    }
    /// A single-line code that carries this look, for chat or Discord.
    pub fn share_code(&self) -> String {
        format!("{LOOK_CODE_PREFIX}{}", b64url_encode(self.line().as_bytes()))
    }
    /// Reads a code made by `share_code`; whitespace and text around it (such as backticks) are ignored.
    pub fn from_share_code(code: &str) -> Option<Theme> {
        let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        let start = compact.find(LOOK_CODE_PREFIX)? + LOOK_CODE_PREFIX.len();
        let data: String = compact[start..].chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '/' | '=')).collect();
        let bytes = b64url_decode(&data)?;
        Theme::parse(std::str::from_utf8(&bytes).ok()?)
    }
}

const LOOK_CODE_PREFIX: &str = "WINRUST-LOOK-1:";
const B64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub(super) fn b64url_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = ((chunk[0] as u32) << 16) | ((chunk.get(1).copied().unwrap_or(0) as u32) << 8) | chunk.get(2).copied().unwrap_or(0) as u32;
        out.push(B64URL[((n >> 18) & 63) as usize] as char);
        out.push(B64URL[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64URL[((n >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(B64URL[(n & 63) as usize] as char);
        }
    }
    out
}

pub(super) fn b64url_decode(s: &str) -> Option<Vec<u8>> {
    let val = |b: u8| -> Option<u32> {
        match b {
            b'A'..=b'Z' => Some((b - b'A') as u32),
            b'a'..=b'z' => Some((b - b'a' + 26) as u32),
            b'0'..=b'9' => Some((b - b'0' + 52) as u32),
            b'-' | b'+' => Some(62),
            b'_' | b'/' => Some(63),
            _ => None,
        }
    };
    let bytes: Vec<u8> = s.bytes().filter(|&b| b != b'=').collect();
    if bytes.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for b in bytes {
        acc = ((acc << 6) | val(b)?) & 0x00FF_FFFF;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1u32 << bits) - 1;
        }
    }
    if bits > 0 && acc != 0 {
        return None; // leftover bits must be zero padding
    }
    Some(out)
}

/// The saved templates, oldest first.
pub fn themes() -> Vec<Theme> {
    // (a byte order mark, left by an editor or a script, is not a part of the first name)
    read_file("themes.txt").unwrap_or_default().trim_start_matches('\u{FEFF}').lines().filter_map(Theme::parse).collect()
}

pub fn try_save_themes(t: &[Theme]) -> std::io::Result<()> {
    write_file("themes.txt", &themes_text(t))?;
    if windows_looks::reload() { broadcast(); }
    Ok(())
}

pub fn save_themes(t: &[Theme]) {
    let _ = try_save_themes(t);
}

pub fn clean_look_name(name: &str) -> String {
    name.replace(['\t', '\r', '\n'], " ").trim().chars().take(60).collect::<String>().trim_end().to_owned()
}

pub fn unique_look_name(list: &[Theme], base: &str) -> String {
    let taken = |n: &str| list.iter().any(|t| t.name.to_lowercase() == n.to_lowercase());
    if !taken(base) { return base.to_owned(); }
    (2..).map(|i| format!("{base} ({i})")).find(|n| !taken(n)).unwrap_or_else(|| base.to_owned())
}

pub fn merge_looks(list: &mut Vec<Theme>, imported: Vec<Theme>) -> usize {
    let mut added = 0;
    for t in imported {
        let mut name = t.name.clone();
        let mut k = 2;
        loop {
            match list.iter().find(|x| x.name == name) {
                None => break,
                Some(x) if x.style == t.style && x.colors == t.colors && x.opacity == t.opacity => { name.clear(); break; }
                Some(_) => { name = format!("{} {}", t.name, k); k += 1; }
            }
        }
        if !name.is_empty() {
            list.push(Theme { name, ..t });
            added += 1;
        }
    }
    added
}

pub fn rename_saved_look(old: &str, name: &str) -> std::io::Result<()> {
    use std::io::ErrorKind;
    let name = clean_look_name(name);
    if name.is_empty() { return Err(ErrorKind::InvalidInput.into()); }
    let before = themes();
    let mut list = before.clone();
    let i = list.iter().position(|t| t.name == old).ok_or(ErrorKind::NotFound)?;
    if list.iter().enumerate().any(|(j,t)| i != j && t.name.to_lowercase() == name.to_lowercase()) {
        return Err(ErrorKind::AlreadyExists.into());
    }
    if name == old { return Ok(()); }
    list[i].name = name.clone();
    let mut pair = windows_looks();
    let changed = pair.light == old || pair.dark == old;
    if pair.light == old { pair.light = name.clone(); }
    if pair.dark == old { pair.dark = name; }
    try_save_themes(&list)?;
    if changed && let Err(e) = super::set_windows_looks(&pair) {
        try_save_themes(&before)?;
        return Err(e);
    }
    Ok(())
}

/// The saved looks as text: one look per line, the same lines `themes.txt` carries — what an export writes and
/// an import reads, so a file of looks travels between machines and stays openable in an editor.
pub fn themes_text(t: &[Theme]) -> String {
    t.iter().map(|t| t.line() + "\n").collect()
}

/// The looks a text carries: every line that parses as one, in order (comments and anything else are left out).
pub fn themes_from_text(text: &str) -> Vec<Theme> {
    text.trim_start_matches('\u{FEFF}').lines().filter_map(Theme::parse).collect()
}

pub fn read_looks_file(path: &std::path::Path) -> std::io::Result<Vec<Theme>> {
    use std::io::{self, Read};
    let mut bytes=Vec::new();
    crate::user_fs::run(|| std::fs::File::open(path)?.take(4*1024*1024+1).read_to_end(&mut bytes))?;
    if bytes.len()>4*1024*1024 { return Err(io::ErrorKind::InvalidData.into()); }
    Ok(decode_looks_file(&bytes))
}

fn decode_looks_file(bytes: &[u8]) -> Vec<Theme> {
    let content=if bytes.starts_with(&[0xFF,0xFE]) {
        String::from_utf16_lossy(&bytes[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0],c[1]])).collect::<Vec<_>>())
    } else { String::from_utf8_lossy(bytes).into_owned() };
    themes_from_text(&content)
}

/// Everything the bar settings window sets, back to how a fresh install looks (the saved templates stay).
pub fn reset_all() {
    reset_side();
    set_bar_size(1);
    set_icon_size(60);
    set_autohide_mode(AutoHide::Off);
    set_floating(false);
    set_align_left(!crate::win11()); // as a fresh install on this Windows: left on 10, centered on 11
    clear_tray_all();
    set_start_left(false);
    set_alttab_per_monitor(false);
    let _ = try_set_corners(Corners::Style);
    Theme { name: String::new(), style: Style::Normal, colors: [u32::MAX; 8], opacity: 100 }.apply();
}


#[cfg(test)]
mod saved_look_tests {
    use super::*;

    #[test]
    fn imported_looks_keep_existing_and_skip_exact_duplicates() {
        let old = Theme { name: "Day".into(), style: Style::Win11Light, colors: [u32::MAX; 8], opacity: 100 };
        let mut looks = vec![old.clone()];
        let mut changed = old.clone();
        changed.opacity = 70;
        assert_eq!(merge_looks(&mut looks, vec![old.clone(), changed.clone(), changed]), 1);
        assert_eq!(looks[0], old);
        assert_eq!(looks[1].name, "Day 2");
        assert_eq!(looks[1].opacity, 70);
        assert_eq!(unique_look_name(&looks, "day"), "day (2)");
        assert_eq!(clean_look_name("  long\tname\n "), "long name");
        let text=themes_text(&looks);
        assert_eq!(decode_looks_file(text.as_bytes()), looks);
        let wide=[vec![0xff,0xfe],text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>()].concat();
        assert_eq!(decode_looks_file(&wide),looks);
    }
}
