//! Track only entries created by extraction.
use std::{fs, io, os::windows::{fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle}, path::{Component, Path, PathBuf}};
use windows_sys::Win32::Foundation::GENERIC_READ;
use windows_sys::Win32::Storage::FileSystem::*;

type Identity = (u64, [u8; 16]);

fn identity(file: &fs::File) -> Option<Identity> {
    let mut info = FILE_ID_INFO::default();
    if unsafe { GetFileInformationByHandleEx(file.as_raw_handle() as _, FileIdInfo, (&raw mut info).cast(), size_of::<FILE_ID_INFO>() as u32) } == 0
        || info.FileId.Identifier == [0; 16] { return None; }
    Some((info.VolumeSerialNumber, info.FileId.Identifier))
}

fn open(path: &Path, access: u32) -> io::Result<fs::File> {
    let file = fs::OpenOptions::new().access_mode(access).share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(crate::exact::exact(path))?;
    if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::other("archive destination contains a reparse point"));
    }
    Ok(file)
}

#[derive(Default)]
pub struct Made(Vec<(PathBuf, PathBuf, Identity)>);

impl Made {
    fn record(&mut self, root: &Path, path: &Path, file: &fs::File) {
        if let Some(id) = identity(file) { self.0.push((root.to_owned(), path.to_owned(), id)); }
    }

    fn dirs(&mut self, root: &Path, dir: &Path, create: bool) -> io::Result<Vec<fs::File>> {
        let rel = dir.strip_prefix(root).map_err(|_| io::ErrorKind::InvalidInput)?;
        let mut path = root.to_owned();
        let mut chain = vec![path.clone()];
        // The destination may itself have missing parents (temporary archive views or nested extraction targets).
        // Guard the nearest existing ancestor, then create and record each missing directory from there.
        if create {
            let mut ancestor = root;
            while crate::exact::symlink_metadata(ancestor).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
                let Some(parent) = ancestor.parent().filter(|p| !p.as_os_str().is_empty()) else { break; };
                chain.push(parent.to_owned());
                ancestor = parent;
            }
            chain.reverse();
        }
        let cleanup_root = chain[0].clone();
        for part in rel.components() {
            let Component::Normal(n) = part else { return Err(io::ErrorKind::InvalidInput.into()); };
            path.push(n);
            chain.push(path.clone());
        }
        let mut guards = Vec::new();
        for path in chain {
            let mut created = false;
            if create {
                match crate::exact::create_dir(&path) {
                    Ok(()) => created = true,
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
                    Err(e) => return Err(e),
                }
            }
            let file = open(&path, FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)?;
            if !file.metadata()?.is_dir() { return Err(io::Error::other("archive destination is not a directory")); }
            if created { self.record(&cleanup_root, &path, &file); }
            guards.push(file);
        }
        Ok(guards)
    }

    pub fn create_dirs(&mut self, root: &Path, dir: &Path) -> io::Result<Vec<fs::File>> {
        self.dirs(root, dir, true)
    }

    pub fn create_file(&mut self, root: &Path, path: PathBuf) -> io::Result<(PathBuf, fs::File, Vec<fs::File>)> {
        let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let guards = self.create_dirs(root, parent)?;
        loop {
            let actual = super::unused(path.clone());
            match crate::exact::File::create_new(&actual) {
                Ok(file) => {
                    self.record(root, &actual, &file);
                    return Ok((actual, file, guards));
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && crate::exact::symlink_metadata(&actual).is_ok_and(|m| !m.is_dir()) => continue,
                Err(e) => return Err(e),
            }
        }
    }

    pub fn guard_dirs(root: &Path, dir: &Path) -> io::Result<Vec<fs::File>> {
        Self::default().dirs(root, dir, false)
    }

    pub fn set_dir_mtime(root: &Path, dir: &Path, time: std::time::SystemTime) -> io::Result<()> {
        let _guards = if dir == root { Vec::new() } else {
            Self::guard_dirs(root, dir.parent().ok_or(io::ErrorKind::InvalidInput)?)?
        };
        // Use the no-follow target handle for timestamp writes; a read-only guard would deny a second write handle.
        let file = open(dir, FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES)?;
        if !file.metadata()?.is_dir() { return Err(io::ErrorKind::InvalidInput.into()); }
        file.set_modified(time)
    }

    pub fn read_file(&self, root: &Path, path: &Path) -> io::Result<(fs::File, Vec<fs::File>)> {
        let guards = Self::guard_dirs(root, path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        let file = open(path, GENERIC_READ)?;
        if !file.metadata()?.is_file() || !self.0.iter().any(|(r, p, id)| r == root && p == path && Some(*id) == identity(&file)) { return Err(io::ErrorKind::InvalidInput.into()); }
        Ok((file, guards))
    }

    pub fn remove(self) {
        for (root, path, id) in self.0.into_iter().rev() {
            let _guards = if path != root {
                let Ok(guards) = Self::guard_dirs(&root, path.parent().unwrap()) else { continue };
                guards
            } else { Vec::new() };
            // Delete by handle, not name.
            let Ok(file) = open(&path, FILE_READ_ATTRIBUTES | 0x10000) else { continue };
            if identity(&file) != Some(id) { continue; }
            let info = FILE_DISPOSITION_INFO { DeleteFile: true };
            unsafe { SetFileInformationByHandle(file.as_raw_handle() as _, FileDispositionInfo, (&raw const info).cast(), size_of::<FILE_DISPOSITION_INFO>() as u32); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn junctions_and_renamed_ancestors_are_refused() {
        use std::os::windows::process::CommandExt;
        let root = std::env::temp_dir().join(format!("rx-made-link-{}", std::process::id()));
        let out = root.join("out");
        let outside = root.join("outside");
        fs::create_dir_all(&out).unwrap();
        fs::create_dir(&outside).unwrap();
        let link = out.join("link");
        assert!(std::process::Command::new("cmd").creation_flags(0x0800_0000).args(["/c", "mklink", "/J"]).arg(&link).arg(&outside).output().unwrap().status.success());
        let mut made = Made::default();
        assert!(made.create_file(&out, link.join("escaped")).is_err());
        assert!(!outside.join("escaped").exists());
        let guards = made.create_dirs(&out, &out).unwrap();
        assert!(fs::rename(&out, root.join("renamed")).is_err());
        drop(guards);
        fs::remove_dir(&link).unwrap();
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn nested_destination_parents_are_guarded_and_removed_only_if_owned() {
        let base = std::env::temp_dir().join(format!("rx-made-parent-{}", std::process::id()));
        fs::create_dir(&base).unwrap();
        let out = base.join("missing").join("nested");
        let mut made = Made::default();
        let (_, f, guards) = made.create_file(&out, out.join("file.txt")).unwrap();
        assert!(fs::rename(base.join("missing"), base.join("renamed")).is_err());
        drop((f, guards));
        let stamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000);
        Made::set_dir_mtime(&out, &out, stamp).unwrap();
        assert_eq!(fs::metadata(&out).unwrap().modified().unwrap(), stamp);
        made.remove();
        assert!(!base.join("missing").exists());
        fs::remove_dir(base).unwrap();
    }

    #[test]
    fn cancellation_keeps_replaced_and_foreign_files() {
        let root = std::env::temp_dir().join(format!("rx-made-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let out = root.join("batch");
        let mut made = Made::default();
        for path in [out.join("a.bin"), out.join(r"sub\b.bin"), out.join("replaced.bin")] {
            let (_, file, guards) = made.create_file(&out, path).unwrap();
            drop((file, guards));
        }
        fs::rename(out.join("replaced.bin"), out.join("old.bin")).unwrap();
        fs::write(out.join("replaced.bin"), "replacement").unwrap();
        fs::write(out.join("notes.txt"), "mine").unwrap();
        made.remove();
        assert_eq!(fs::read(out.join("notes.txt")).unwrap(), b"mine");
        assert_eq!(fs::read(out.join("replaced.bin")).unwrap(), b"replacement");
        assert!(!out.join("a.bin").exists() && !out.join("sub").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
