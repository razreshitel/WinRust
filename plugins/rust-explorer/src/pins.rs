//! Rust Explorer Quick access and Windows pins.
use std::{env, fs, io::{self, Write}, os::windows::ffi::OsStrExt, path::{Path, PathBuf}, ptr, sync::OnceLock};
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos};
use windows_sys::Win32::{Foundation::*, Globalization::{CSTR_EQUAL, CompareStringOrdinal}, System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject}, UI::WindowsAndMessaging::RegisterWindowMessageW};
use winrust_common::t;

const HEADER: &str = "# WinRust Quick access v1";
const NATIVE_HEADER: &str = "# Windows pins v1";
const NATIVE_PREFIX: &str = "# native: ";

pub struct KnownFolder { pub path: PathBuf, pub label: &'static str, pub glyph: &'static str }

pub fn known_folders() -> Vec<KnownFolder> {
    [
        (&FOLDERID_Desktop, t!("Рабочий стол", "Desktop", ar: "سطح المكتب", ja: "デスクトップ", pt: "Área de Trabalho", zh: "桌面", es: "Escritorio", fr: "Bureau", tr: "Masaüstü", tw: "桌面", ko: "바탕 화면", uk: "Робочий стіл", de: "Desktop", pl: "Pulpit"), "\u{E7F4}"),
        (&FOLDERID_Downloads, t!("Загрузки", "Downloads", ar: "التنزيلات", ja: "ダウンロード", pt: "Downloads", zh: "下载", es: "Descargas", fr: "Téléchargements", tr: "İndirilenler", tw: "下載", ko: "다운로드", uk: "Завантаження", de: "Downloads", pl: "Pobrane"), "\u{E896}"),
        (&FOLDERID_Documents, t!("Документы", "Documents", ar: "المستندات", ja: "ドキュメント", pt: "Documentos", zh: "文档", es: "Documentos", de: "Dokumente", tr: "Belgeler", tw: "文件", ko: "문서", uk: "Документи", pl: "Dokumenty"), "\u{E8A5}"),
        (&FOLDERID_Pictures, t!("Изображения", "Pictures", ar: "الصور", ja: "ピクチャ", pt: "Imagens", zh: "图片", es: "Imágenes", de: "Bilder", fr: "Images", tr: "Resimler", tw: "圖片", ko: "사진", uk: "Зображення", pl: "Obrazy"), "\u{E91B}"),
        (&FOLDERID_Music, t!("Музыка", "Music", ar: "الموسيقى", ja: "ミュージック", pt: "Música", zh: "音乐", es: "Música", de: "Musik", fr: "Musique", tr: "Müzik", tw: "音樂", ko: "음악", uk: "Музика", pl: "Muzyka"), "\u{E8D6}"),
        (&FOLDERID_Videos, t!("Видео", "Videos", ar: "مقاطع الفيديو", ja: "ビデオ", pt: "Vídeos", zh: "视频", es: "Vídeos", fr: "Vidéos", tr: "Videolar", tw: "影片", ko: "동영상", uk: "Відео", de: "Videos", pl: "Wideo"), "\u{E714}"),
    ].into_iter().filter_map(|(id, label, glyph)| {
        let path = crate::sh::known_dir(id).and_then(|p| normalize(&p))?;
        path.is_dir().then_some(KnownFolder { path, label, glyph })
    }).collect()
}

pub fn heading() -> &'static str {
    t!("Быстрый доступ", "Quick access", ar: "الوصول السريع", ja: "クイック アクセス", pt: "Acesso rápido", zh: "快速访问", cs: "Rychlý přístup", es: "Acceso rápido", de: "Schnellzugriff", fr: "Accès rapide", tr: "Hızlı erişim", tw: "快速存取", ko: "빠른 액세스", uk: "Швидкий доступ", pl: "Szybki dostęp")
}

/// The name a pin is shown by: a known folder's own, else the last part of the path (all of a drive or a share).
pub fn title(path: &Path, folders: &[KnownFolder]) -> String {
    match folders.iter().find(|f| same_path(&f.path, path)) {
        Some(f) => f.label.into(),
        None => path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned(),
    }
}

fn file() -> io::Result<PathBuf> {
    env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"WinRust\rust-explorer-pins.txt"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "APPDATA is not available"))
}

pub(crate) fn normalize(path: &Path) -> Option<PathBuf> {
    let text = path.to_str()?;
    if text.contains(['\r', '\n', '\0']) { return None; }
    if let Some(server) = unc_server_root(text) {
        // `\\server` (a share server's root) is not "absolute" to std::path, but is a valid pin.
        return Some(PathBuf::from(format!(r"\\{server}")));
    }
    if !path.is_absolute() { return None; }
    // Normalize without resolving the target, which may be a disconnected share.
    Some(std::path::absolute(path).ok()?.components().collect())
}

/// The server name of a bare `\\server` (or `//server`) path, if that is all the path is.
fn unc_server_root(text: &str) -> Option<&str> {
    let rest = text.strip_prefix(r"\\").or_else(|| text.strip_prefix("//"))?;
    if rest.starts_with(['?', '.', '\\', '/']) { return None; }
    let server = rest.trim_end_matches(['\\', '/']);
    if server.is_empty() || server.contains(['\\', '/']) { return None; }
    Some(server)
}

/// Compare paths that have already been normalized at input.
pub fn same_path(a: &Path, b: &Path) -> bool {
    let (a, b): (Vec<u16>, Vec<u16>) = (a.as_os_str().encode_wide().collect(), b.as_os_str().encode_wide().collect());
    unsafe { CompareStringOrdinal(a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32, 1) == CSTR_EQUAL }
}

fn defaults(folders: &[KnownFolder]) -> Vec<PathBuf> {
    let mut paths = Vec::<PathBuf>::new();
    for folder in folders {
        if !paths.iter().any(|p| same_path(p, &folder.path)) { paths.push(folder.path.clone()); }
    }
    paths
}

fn decode(text: &str, folders: &[KnownFolder]) -> io::Result<Vec<PathBuf>> {
    let mut lines = text.trim_start_matches('\u{feff}').lines().peekable();
    let explicit = lines.peek() == Some(&HEADER);
    let mut paths = if explicit {
        lines.next();
        Vec::new()
    } else if lines.peek().is_some_and(|line| line.starts_with("# WinRust Quick access")) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Unsupported Quick access file version"));
    } else {
        defaults(folders)
    };
    for line in lines {
        let Some(path) = normalize(Path::new(if explicit { line } else { line.trim() })) else { continue };
        if !paths.iter().any(|p| same_path(p, &path)) { paths.push(path); }
    }
    Ok(paths)
}

#[derive(Debug, PartialEq)]
struct PinList { paths: Vec<PathBuf>, native: Option<Vec<PathBuf>> }

fn contains(paths: &[PathBuf], path: &Path) -> bool { paths.iter().any(|p| same_path(p, path)) }

fn read_state(file: &Path, folders: &[KnownFolder]) -> io::Result<PinList> {
    match fs::read_to_string(file) {
        Ok(text) => {
            let paths = decode(&text, folders)?;
            let native = text.lines().any(|line| line == NATIVE_HEADER).then(|| text.lines()
                .filter_map(|line| line.strip_prefix(NATIVE_PREFIX).and_then(|p| normalize(Path::new(p))))
                .filter(|p| contains(&paths, p)).collect());
            Ok(PinList { paths, native })
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(PinList { paths: defaults(folders), native: None }),
        Err(e) => Err(e),
    }
}

fn reconcile(mut list: PinList, native: Option<&[PathBuf]>) -> PinList {
    let Some(native) = native else { return list; };
    let previously_native = list.native.unwrap_or_else(|| list.paths.iter().filter(|p| contains(native, p)).cloned().collect());
    list.paths.retain(|p| !contains(&previously_native, p) || contains(native, p));
    let mut managed: Vec<_> = previously_native.into_iter().filter(|p| contains(native, p) && contains(&list.paths, p)).collect();
    for path in native {
        if !contains(&list.paths, path) { list.paths.push(path.clone()); managed.push(path.clone()); }
    }
    list.native = Some(managed);
    list
}

pub fn load(folders: &[KnownFolder]) -> Vec<PathBuf> {
    let local = file().and_then(|f| read_state(&f, folders))
        .unwrap_or_else(|_| PinList { paths: defaults(folders), native: None });
    reconcile(local, crate::explorer_pins::pinned_folders_checked().as_deref()).paths
}

pub fn import_explorer_once(folders: &[KnownFolder]) {
    let Ok(file) = file() else { return; };
    let _ = import_explorer(&file, folders);
}

fn import_explorer(file: &Path, folders: &[KnownFolder]) -> io::Result<()> {
    let _guard = EditLock::acquire()?;
    let Some(native) = crate::explorer_pins::pinned_folders_checked() else { return Ok(()); };
    let mut list = read_state(file, folders)?;
    if list.native.is_some() { return Ok(()); }
    if !file.exists() {
        let mut paths = native.clone();
        for folder in folders {
            if !contains(&paths, &folder.path) { paths.push(folder.path.clone()); }
        }
        list.paths = paths;
    }
    let list = reconcile(list, Some(&native));
    write_list(file, &list)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Action { Pin, Unpin }

impl Action {
    pub fn for_path(path: &Path, pins: &[PathBuf]) -> Option<Self> {
        let path = normalize(path)?;
        if pins.iter().any(|p| same_path(p, &path)) { Some(Self::Unpin) }
        else { path.is_dir().then_some(Self::Pin) }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pin => t!("Закрепить в быстром доступе", "Pin to Quick access", ar: "التثبيت في الوصول السريع", ja: "クイック アクセスにピン留め", pt: "Fixar no Acesso rápido", zh: "固定到快速访问", es: "Anclar a Acceso rápido", de: "An Schnellzugriff anheften", fr: "Épingler à l’accès rapide", tr: "Hızlı erişime sabitle", tw: "釘選到快速存取", uk: "Закріпити у швидкому доступі", pl: "Przypnij do Szybkiego dostępu"),
            Self::Unpin => t!("Открепить от быстрого доступа", "Unpin from Quick access", ar: "إلغاء التثبيت من الوصول السريع", ja: "クイック アクセスからピン留めを解除", pt: "Desafixar do Acesso rápido", zh: "从快速访问取消固定", es: "Desanclar de Acceso rápido", de: "Von Schnellzugriff lösen", fr: "Désépingler de l’accès rapide", tr: "Hızlı erişimden kaldır", tw: "從快速存取取消釘選", uk: "Відкріпити від швидкого доступу", pl: "Odepnij od Szybkiego dostępu"),
        }
    }
}

pub(crate) struct EditLock(HANDLE);

impl EditLock {
    pub(crate) fn acquire() -> io::Result<Self> { Self::named(r"Local\WinRust.RustExplorer.QuickAccessEdit") }

    pub(crate) fn named(name: &str) -> io::Result<Self> {
        let name = crate::w(name);
        let handle = unsafe { CreateMutexW(ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() { return Err(io::Error::last_os_error()); }
        match unsafe { WaitForSingleObject(handle, 2_000) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle)),
            result => {
                let error = if result == WAIT_TIMEOUT { io::ErrorKind::TimedOut.into() } else { io::Error::last_os_error() };
                unsafe { CloseHandle(handle) };
                Err(error)
            }
        }
    }
}

impl Drop for EditLock {
    fn drop(&mut self) { unsafe { ReleaseMutex(self.0); CloseHandle(self.0); } }
}

pub fn edit(h: isize, path: &Path, action: Action, folders: &[KnownFolder]) -> io::Result<()> {
    let path = normalize(path).ok_or(io::ErrorKind::InvalidInput)?;
    let file = file()?;
    let _guard = EditLock::acquire()?;
    let native = crate::explorer_pins::pinned_folders_checked();
    let mut list = reconcile(read_state(&file, folders)?, native.as_deref());
    let was_native = native.as_ref().or(list.native.as_ref()).is_some_and(|paths| contains(paths, &path));
    let pin = action == Action::Pin;
    if pin || was_native || native.is_none() {
        let verified = crate::sh::quick_access::pin_change(h, &path, true, pin)?;
        if !verified && !pin && was_native {
            return Err(io::Error::other("Windows does not offer unpinning this folder"));
        }
        if verified {
            let refreshed = crate::explorer_pins::pinned_folders_checked();
            list = reconcile(list, refreshed.as_deref());
        }
    }
    match (action, list.paths.iter().position(|p| same_path(p, &path))) {
        (Action::Pin, None) => list.paths.push(path),
        (Action::Unpin, Some(i)) => { list.paths.remove(i); }
        _ => {}
    }
    if let Some(native) = &mut list.native { native.retain(|p| contains(&list.paths, p)); }
    write_list(&file, &list)
}

/// Moves the pinned folder `path` to place `to` of the list without it (dragged in the left pane).
pub fn move_to(path: &Path, to: usize, folders: &[KnownFolder]) -> io::Result<()> {
    let path = normalize(path).ok_or(io::ErrorKind::InvalidInput)?;
    update(folders, |paths| match paths.iter().position(|p| same_path(p, &path)) {
        Some(from) => reorder(paths, from, to),
        None => false, // another window has unpinned it meanwhile
    })
}

/// `paths` with the entry at `from` moved to place `to` of the list without it; false when nothing moved.
fn reorder(paths: &mut Vec<PathBuf>, from: usize, to: usize) -> bool {
    if from >= paths.len() { return false; }
    let p = paths.remove(from);
    let to = to.min(paths.len());
    paths.insert(to, p);
    to != from
}

/// Where a pin dragged from place `from` lands when dropped at gap `gap` (0 = above the first pin, n = below the last):
/// its place in the list without it.
pub fn drop_place(from: usize, gap: usize) -> usize {
    if gap > from { gap - 1 } else { gap }
}

fn write_list(file: &Path, list: &PinList) -> io::Result<()> {
    fs::create_dir_all(file.parent().expect("settings directory"))?;
    let temp = file.with_extension(format!("{}.tmp", std::process::id()));
    let result = (|| {
        let mut out = fs::File::create(&temp)?;
        writeln!(out, "{HEADER}")?;
        for path in &list.paths { writeln!(out, "{}", path.display())?; }
        if let Some(native) = &list.native {
            writeln!(out, "{NATIVE_HEADER}")?;
            for path in native { writeln!(out, "{NATIVE_PREFIX}{}", path.display())?; }
        }
        drop(out);
        fs::rename(&temp, file) // readers see either the complete old list or the complete new one
    })();
    if result.is_err() { let _ = fs::remove_file(temp); }
    result
}

/// Reads the list, lets `change` edit it and writes it back when it says it changed.
fn update(folders: &[KnownFolder], change: impl FnOnce(&mut Vec<PathBuf>) -> bool) -> io::Result<()> {
    let file = file()?;
    // Two windows must not read the same old list and each overwrite the other's edit.
    let _guard = EditLock::acquire()?;
    let mut list = reconcile(read_state(&file, folders)?, crate::explorer_pins::pinned_folders_checked().as_deref());
    if !change(&mut list.paths) { return Ok(()); }
    write_list(&file, &list)
}

pub fn changed_msg() -> u32 {
    static MSG: OnceLock<u32> = OnceLock::new();
    *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(crate::w("WinRustQuickAccessChanged").as_ptr()) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders() -> [KnownFolder; 2] {
        [KnownFolder { path: r"C:\Users\ex\Desktop".into(), label: "Desktop", glyph: "" },
            KnownFolder { path: r"D:\My Pictures".into(), label: "Pictures", glyph: "" }]
    }

    #[test]
    fn live_windows_pins_preserve_local_entries_and_track_native_removals() {
        let p = |name| PathBuf::from(format!(r"C:\{name}"));
        let local = PinList { paths: vec![p("OnlyRust"), p("OldWindows")], native: None };
        let first = reconcile(local, Some(&[p("OldWindows"), p("NewWindows")]));
        assert_eq!(first.paths, [p("OnlyRust"), p("OldWindows"), p("NewWindows")]);
        assert_eq!(first.native, Some(vec![p("OldWindows"), p("NewWindows")]));
        let later = reconcile(first, Some(&[p("NewWindows"), p("AnotherWindows")]));
        assert_eq!(later.paths, [p("OnlyRust"), p("NewWindows"), p("AnotherWindows")]);
        let unavailable = reconcile(later, None);
        assert_eq!(unavailable.paths, [p("OnlyRust"), p("NewWindows"), p("AnotherWindows")]);
    }

    #[test]
    fn a_local_pin_survives_an_external_windows_pin_and_unpin() {
        let path = PathBuf::from(r"C:\Local");
        let list = PinList { paths: vec![path.clone()], native: Some(vec![]) };
        let both = reconcile(list, Some(std::slice::from_ref(&path)));
        assert_eq!(both.native, Some(vec![]));
        assert_eq!(reconcile(both, Some(&[])).paths, [path]);
    }

    #[test]
    fn pin_metadata_keeps_the_existing_format_readable() {
        let dir = env::temp_dir().join(format!("rx-pins-native-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("pins.txt");
        let p = PathBuf::from(r"C:\WindowsPin");
        let list = PinList { paths: vec![p.clone(), r"D:\OnlyRust".into()], native: Some(vec![p]) };
        write_list(&file, &list).unwrap();
        assert_eq!(read_state(&file, &folders()).unwrap(), list);
        assert_eq!(decode(&fs::read_to_string(&file).unwrap(), &folders()).unwrap(), list.paths);
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn legacy_pins_keep_defaults_and_skip_duplicate_spellings() {
        let paths = decode("d:/MY PICTURES/\r\nE:\\目录\r\nE:\\目录\\.\\\r\n", &folders()).unwrap();
        assert_eq!(paths, [PathBuf::from(r"C:\Users\ex\Desktop"), r"D:\My Pictures".into(), r"E:\目录".into()]);
    }

    #[test]
    fn an_explicit_list_preserves_order_and_can_remove_all_defaults() {
        let paths = decode(&format!("\u{feff}{HEADER}\r\n\\\\server\\share\\文件夹\r\nD:\\My Pictures\r\n"), &folders()).unwrap();
        assert_eq!(paths, [PathBuf::from(r"\\server\share\文件夹"), r"D:\My Pictures".into()]);
        assert!(decode(&format!("{HEADER}\n"), &folders()).unwrap().is_empty());
        assert!(decode("# WinRust Quick access v2\n", &folders()).is_err());
    }

    #[test]
    fn a_share_server_root_is_a_valid_pin() {
        let paths = decode(&format!("{HEADER}\r\n\\\\server\r\n\\\\Server\\\r\n//server/share/Sub\r\n\\\\server\\share\r\n"), &folders()).unwrap();
        assert_eq!(paths, [PathBuf::from(r"\\server"), PathBuf::from(r"\\server\share\Sub"), PathBuf::from(r"\\server\share\")]);
        assert!(normalize(Path::new(r"\server")).is_none());
        assert!(normalize(Path::new(r"\\")).is_none());
    }

    #[test]
    fn a_dragged_pin_lands_in_the_gap_it_was_dropped_in() {
        let list = || -> Vec<PathBuf> { ["a", "b", "c", "d"].map(PathBuf::from).into() };
        let dropped = |from: usize, gap: usize| {
            let mut v = list();
            let moved = reorder(&mut v, from, drop_place(from, gap));
            (v.iter().map(|p| p.to_string_lossy().into_owned()).collect::<String>(), moved)
        };
        assert_eq!(dropped(0, 4), ("bcda".into(), true)); // the first one below the last
        assert_eq!(dropped(3, 0), ("dabc".into(), true)); // the last one above the first
        assert_eq!(dropped(1, 3), ("acbd".into(), true)); // down past one
        assert_eq!(dropped(2, 1), ("acbd".into(), true)); // up past one
        assert_eq!(dropped(1, 1), ("abcd".into(), false)); // the gap above itself
        assert_eq!(dropped(1, 2), ("abcd".into(), false)); // the gap below itself
        let mut v = list();
        assert!(!reorder(&mut v, 9, 0)); // gone meanwhile
        assert!(reorder(&mut v, 0, 99) && v.last() == Some(&PathBuf::from("a"))); // past the end: last
    }
}
