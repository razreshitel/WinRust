//! Windows Libraries, independent of Quick access.
use std::{cell::RefCell, collections::HashSet, path::{Path, PathBuf}};
use windows::{core::*, Win32::{System::{Com::*, SystemServices::SFGAO_FOLDER}, UI::Shell::*}};
use super::portable::{children, name_of};
use crate::{Row, SIZE_UNKNOWN};

pub(crate) const ROOT: &str = "::{031E4825-7B94-4DC3-B131-E946B44C8DD5}";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Library { pub path: PathBuf, pub title: String }

thread_local! { static CATALOG: RefCell<Vec<Library>> = const { RefCell::new(Vec::new()) }; }

pub(crate) fn is_library(path: &Path) -> bool {
    path.strip_prefix(ROOT).is_ok_and(|p| p.components().count() == 1
        && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("library-ms")))
}

pub(crate) fn heading() -> &'static str { winrust_common::t!("Библиотеки", "Libraries") }

fn apartment<T>(run: impl FnOnce() -> T) -> Option<T> {
    if !unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok() { return None; }
    struct Com;
    impl Drop for Com { fn drop(&mut self) { unsafe { CoUninitialize(); } } }
    let _com = Com;
    Some(run())
}

fn root_items() -> Option<Vec<IShellItem>> {
    unsafe {
        let root = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_Libraries, KF_FLAG_DEFAULT, None).ok()?;
        children(&root)
    }
}

fn catalog() -> Option<Vec<Library>> {
    unsafe {
        let mut out = Vec::new();
        for item in root_items()? {
            let Some(name) = name_of(&item, SIGDN_DESKTOPABSOLUTEPARSING) else { continue };
            let path = PathBuf::from(name);
            if !is_library(&path) || out.iter().any(|lib: &Library| lib.path == path) { continue; }
            let title = name_of(&item, SIGDN_NORMALDISPLAY).unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into_owned());
            out.push(Library { path, title });
        }
        Some(out)
    }
}

pub(crate) fn list() -> Vec<Library> {
    if let Some(new) = apartment(catalog).flatten() { CATALOG.set(new); }
    CATALOG.with_borrow(|list| list.clone())
}

pub(crate) fn title(path: &Path) -> String {
    CATALOG.with_borrow(|list| list.iter().find(|lib| lib.path == path).map(|lib| lib.title.clone()))
        .unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into_owned())
}

// Absolute paths preserve duplicate names.
fn rows_of_paths(entries: impl IntoIterator<Item = (PathBuf, bool)>) -> Vec<Row> {
    use std::os::windows::fs::MetadataExt;
    let mut seen = HashSet::new();
    entries.into_iter().filter_map(|(path, folder)| {
        if !path.is_absolute() || !seen.insert(path.clone()) { return None; }
        let name = path.to_str()?.to_owned();
        let data = (!crate::finding::remote(&path)).then(|| crate::exact::metadata(&path).ok()).flatten();
        let size = if folder { SIZE_UNKNOWN } else { data.as_ref().map_or(SIZE_UNKNOWN, |m| m.len()) };
        let time = data.as_ref().map_or(0, |m| m.last_write_time());
        Some(Row { avail: 0, display_date: None, name, dir: folder, size, time, icon: -1, thumb: -2, hdr: false, grp: -1 })
    }).collect()
}

pub(crate) fn activated(h: crate::HWND) {
    use std::{cell::Cell, time::{Duration, Instant}};
    thread_local! { static LAST: Cell<Option<Instant>> = const { Cell::new(None) }; }
    if !is_library(&crate::cur_dir()) || crate::ui::searching() || crate::listing::loading() || crate::jobs::busy() { return; }
    let now = Instant::now();
    if LAST.get().is_none_or(|last| now.duration_since(last) >= Duration::from_secs(1)) {
        LAST.set(Some(now));
        crate::reload_kept(h);
    }
}

pub(crate) fn rows(dir: &Path) -> Option<Vec<Row>> {
    if !is_library(dir) { return None; }
    apartment(|| unsafe {
        let item = root_items()?.into_iter().find(|item| name_of(item, SIGDN_DESKTOPABSOLUTEPARSING)
            .is_some_and(|p| Path::new(&p) == dir))?;
        Some(rows_of_paths(children(&item)?.iter().filter_map(|child| {
            let path = PathBuf::from(name_of(child, SIGDN_FILESYSPATH)?);
            let folder = child.GetAttributes(SFGAO_FOLDER).ok()?.contains(SFGAO_FOLDER);
            Some((path, folder))
        })))
    }).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn library_namespaces_are_distinct_from_pins_and_folders() {
        let music = Path::new(ROOT).join("Music.library-ms");
        assert!(is_library(&music));
        assert!(crate::no_folder(&music));
        assert!(!is_library(Path::new(ROOT)));
        assert!(!is_library(&music.join("child")));
        assert!(!is_library(Path::new(r"C:\Music")));
        assert!(crate::pins::normalize(&music).is_none());
        assert_eq!(crate::up_target(&music), Some(crate::THIS_PC.into()));
    }

    #[test]
    fn duplicate_filenames_keep_real_locations() {
        let root = std::env::temp_dir().join(format!("rx-library-paths-{}", std::process::id()));
        let a = root.join(r"a\same.txt");
        let b = root.join(r"b\same.txt");
        for p in [&a, &b] {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "fixture").unwrap();
        }
        let rows = rows_of_paths([(a.clone(), false), (b.clone(), false),
            (a.clone(), false), ("relative".into(), false)]);
        assert_eq!(rows.len(), 2);
        let music = Path::new(ROOT).join("Music.library-ms");
        assert_eq!(crate::exact::row_path(&music, &rows[0].name), a);
        assert_eq!(crate::exact::row_path(&music, &rows[1].name), b);
        std::fs::remove_dir_all(root).unwrap();
    }
}
