use crate::style as st;
use crate::user_fs;
use std::{fs, io::{self, Read, Write}, path::{Path, PathBuf}};

// Version 1: bar size, icon percentage, opacity, edge and auto-hide.
// The last two are indexes in the settings UI order, not enum discriminants.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Snapshot([u8; 5]);

fn seal(body: &str) -> String {
    format!("{body}\n{}\n", crate::store::sha256_hex(body.as_bytes()))
}

impl Snapshot {
    fn current() -> Self {
        let side = st::SIDES.iter().position(|s| *s == st::side()).unwrap_or_default();
        let hide = st::AUTOHIDES.iter().position(|s| *s == st::autohide_mode()).unwrap_or_default();
        Self([st::bar_size(), st::icon_size(), st::bar_opacity(), side as u8, hide as u8])
    }

    fn encode(self) -> String {
        let [size, icon, opacity, edge, hide] = self.0;
        seal(&format!("WR1 {size} {icon} {opacity} {edge} {hide}"))
    }

    fn merge(mut self, other: Self, scope: usize) -> Self {
        if scope != 2 { self.0[..3].copy_from_slice(&other.0[..3]); }
        if scope != 1 { self.0[3..].copy_from_slice(&other.0[3..]); }
        self
    }
}

fn decode(text: &str) -> io::Result<Snapshot> {
    let bad = || io::Error::from(io::ErrorKind::InvalidData);
    let mut parts = text.split_ascii_whitespace();
    if parts.next() != Some("WR1") { return Err(bad()); }
    let mut values = [0; 5];
    for v in &mut values { *v = parts.next().and_then(|p| p.parse().ok()).ok_or_else(bad)?; }
    let [size, icon, opacity, edge, hide] = values;
    if !st::BAR_SIZES.contains(&size) || !st::ICON_SIZES.contains(&icon) || opacity > 100
        || edge as usize >= st::SIDES.len() || hide as usize >= st::AUTOHIDES.len()
        || Snapshot(values).encode() != text { return Err(bad()); }
    Ok(Snapshot(values))
}

fn read(path: &Path) -> io::Result<Snapshot> {
    let mut text = String::new();
    user_fs::run(|| fs::File::open(path)?.take(256).read_to_string(&mut text))?;
    decode(&text)
}

fn write(path: &Path, snapshot: Snapshot) -> io::Result<()> {
    user_fs::run(|| {
        let mut file = fs::File::create_new(path)?;
        file.write_all(snapshot.encode().as_bytes())?;
        file.sync_all()
    })?;
    if read(path)? != snapshot { return Err(io::ErrorKind::InvalidData.into()); }
    Ok(())
}

fn apply(old: Snapshot, new: Snapshot, mut set: impl FnMut(usize, u8) -> io::Result<()>) -> io::Result<()> {
    for (i, value) in new.0.into_iter().enumerate() {
        if old.0[i] == value { continue; }
        if let Err(err) = set(i, value) {
            let mut rollback = Ok(());
            for j in (0..i).rev() {
                if old.0[j] != new.0[j] { rollback = rollback.and(set(j, old.0[j])); }
            }
            rollback?;
            return Err(err);
        }
    }
    Ok(())
}

fn folder() -> io::Result<PathBuf> {
    let root = std::env::var_os("APPDATA").ok_or(io::ErrorKind::NotFound)?;
    Ok(PathBuf::from(root).join("WinRust").join("Bar backups"))
}

pub fn restore(path: &Path, scope: usize) -> io::Result<PathBuf> {
    if scope > 2 { return Err(io::ErrorKind::InvalidInput.into()); }
    let old = Snapshot::current();
    let new = old.merge(read(path)?, scope);
    if crate::policy::read_shell_policy().no_set_taskbar || (old.0[2] != new.0[2] && st::following_windows()) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let dir = folder()?;
    user_fs::create_dir_all(&dir)?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
    let backup = dir.join(format!("before-{stamp}.wrbar"));
    write(&backup, old)?;
    apply(old, new, |i, v| match i {
        0 => st::try_set_bar_size(v),
        1 => st::try_set_icon_size(v),
        2 => st::try_set_bar_opacity(v),
        3 => st::try_set_side(st::SIDES[v as usize]),
        _ => st::try_set_autohide_mode(st::AUTOHIDES[v as usize]),
    })?;
    Ok(backup)
}

pub fn export(path: &Path) -> io::Result<PathBuf> {
    write(path, Snapshot::current())?;
    Ok(path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_corrupt_unknown_or_out_of_range_values() {
        let valid = Snapshot([1, 60, 85, 0, 1]);
        let text = valid.encode();
        assert_eq!(decode(&text).unwrap(), valid);
        assert!(decode(&text.replace("60", "70")).is_err());
        for bad in ["WR2 1 60 85 0 1", "WR1 1 61 85 0 1", "WR1 1 60 85 0 1 ../a.exe", "WR1 1 60 85 4 1"] {
            assert!(decode(&seal(bad)).is_err());
        }
    }
    #[test]
    fn backup_is_verified_and_never_overwrites_an_existing_file() {
        let file = std::env::temp_dir().join(format!("wrbar-{}-{}.wrbar", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let old = Snapshot([3, 100, 0, 3, 2]);
        write(&file, old).unwrap();
        assert!(write(&file, Snapshot([1, 60, 85, 0, 1])).is_err());
        assert_eq!(read(&file).unwrap(), old);
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn selective_restore_and_failure() {
        let old = Snapshot([1, 60, 85, 0, 1]);
        let new = Snapshot([2, 70, 100, 2, 2]);
        assert_eq!(old.merge(new, 1).0, [2, 70, 100, 0, 1]);
        assert_eq!(old.merge(new, 2).0, [1, 60, 85, 2, 2]);
        let mut live = old;
        apply(old, new, |i, value| { live.0[i] = value; Ok(()) }).unwrap();
        assert_eq!(live, new);
        live = old;
        let result = apply(old, new, |i, v| {
            if i == 3 && v == 2 { return Err(std::io::ErrorKind::PermissionDenied.into()); }
            live.0[i] = v;
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(live, old);
    }
}
