use std::{io, path::{Path, PathBuf}, time::Duration};
use windows::{core::*, Win32::{Foundation::*, System::{Com::*, SystemServices::SFGAO_FOLDER}, UI::{Shell::*, WindowsAndMessaging::*}}};
use super::{clip::selection_ui, menu_util::{command_verb, query_shell_menu, CMIC_MASK_NOASYNC}};

const QUICK: &str = "::{679F85CB-0220-4080-B29B-5540CC05AAB6}";
const PINNED: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x30c8eef4_a832_41e2_ab32_e3c3ca28fd29), pid: 4 };

pub(crate) struct HomeEntry { pub path: PathBuf, pub folder: bool, pub pinned: bool }

fn apartment<T>(run: impl FnOnce() -> T) -> Option<T> {
    if !unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok() { return None; }
    struct Com;
    impl Drop for Com { fn drop(&mut self) { unsafe { CoUninitialize(); } } }
    let _com = Com;
    Some(run())
}

fn catalog() -> Option<Vec<(IShellItem, HomeEntry)>> {
    unsafe {
        let home: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(crate::home::HOME), None::<&IBindCtx>)
            .or_else(|_| SHCreateItemFromParsingName(&HSTRING::from(QUICK), None::<&IBindCtx>)).ok()?;
        let items: IEnumShellItems = home.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems).ok()?;
        let mut out = Vec::new();
        for _ in 0..4096 {
            let mut next = [None];
            let mut fetched = 0;
            items.Next(&mut next, Some(&mut fetched)).ok()?;
            if fetched == 0 { return Some(out); }
            let item: IShellItem = next[0].take()?;
            let Ok(name) = item.GetDisplayName(SIGDN_FILESYSPATH) else { continue; };
            let value = name.to_string().ok();
            CoTaskMemFree(Some(name.0.cast()));
            let Some(path) = value.as_deref().and_then(|s| crate::pins::normalize(Path::new(s))) else { continue; };
            let folder = item.GetAttributes(SFGAO_FOLDER).ok()?.contains(SFGAO_FOLDER);
            let pinned = item.cast::<IShellItem2>().ok()?.GetBool(&PINNED).ok()?.as_bool();
            out.push((item, HomeEntry { path, folder, pinned }));
        }
        None
    }
}

pub(crate) fn home_entries() -> Option<Vec<HomeEntry>> {
    apartment(|| catalog().map(|items| items.into_iter().map(|(_, entry)| entry).collect())).flatten()
}

fn namespace_menu(hwnd: HWND, item: &IShellItem) -> Result<IContextMenu> {
    unsafe {
        let pidl = SHGetIDListFromObject(item)?;
        let result = (|| {
            let parent: IShellFolder = SHBindToParent(pidl, None)?;
            parent.GetUIObjectOf(hwnd, &[ILFindLastID(pidl) as *const _], None)
        })();
        CoTaskMemFree(Some(pidl.cast()));
        result
    }
}

fn invoke(hwnd: HWND, cm: &IContextMenu, verb: &str) -> io::Result<bool> {
    unsafe {
        let menu = CreatePopupMenu().map_err(shell_error)?;
        let _menu = crate::menu::Popup::new(menu.0);
        query_shell_menu(cm, menu, CMF_NORMAL).map_err(shell_error)?;
        let id = (0..GetMenuItemCount(Some(menu)).max(0)).map(|pos| GetMenuItemID(menu, pos))
            .find(|&id| (1..=0x7fff).contains(&id) && command_verb(cm, id as i32).as_deref() == Some(verb));
        let Some(id) = id else { return Ok(false); };
        let info = CMINVOKECOMMANDINFOEX { cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
            hwnd, fMask: CMIC_MASK_NOASYNC, lpVerb: PCSTR((id - 1) as usize as *const u8), nShow: SW_SHOWNORMAL.0, ..Default::default() };
        cm.InvokeCommand(&info as *const _ as *const CMINVOKECOMMANDINFO).map_err(shell_error)?;
        Ok(true)
    }
}

fn shell_error(err: Error) -> io::Error { io::Error::other(super::error_text(&err)) }

pub(crate) fn pin_change(h: isize, path: &Path, folder: bool, pin: bool) -> io::Result<bool> {
    apartment(|| {
        let hwnd = HWND(h as _);
        let matches = |entry: &HomeEntry| entry.folder == folder && crate::pins::same_path(&entry.path, path);
        let Some(items) = catalog() else { return Ok(false); };
        let native = items.iter().find(|(_, entry)| matches(entry) && entry.pinned);
        if native.is_some() == pin {
            let agreed = !folder || crate::explorer_pins::pinned_folders_checked()
                .is_some_and(|paths| paths.iter().any(|p| crate::pins::same_path(p, path)) == pin);
            return if agreed { Ok(true) } else { Err(io::Error::other("Windows Quick access views disagree")) };
        }
        let menu = if let Some((item, _)) = native { namespace_menu(hwnd, item) }
            else { selection_ui(hwnd, &[path.to_path_buf()], false) };
        let Ok(cm): Result<IContextMenu> = menu else { return Ok(false); };
        let verb = match (folder, pin) {
            (true, true) => "pintohome", (true, false) => "unpinfromhome",
            (false, true) => "pintohomefile", (false, false) => "unpinfromhomefile",
        };
        if !invoke(hwnd, &cm, verb)? { return Ok(false); }
        drop(cm); drop(items);
        for delay in [0, 100, 200, 400, 800] {
            std::thread::sleep(Duration::from_millis(delay));
            let home_ok = catalog().is_some_and(|items| items.iter().any(|(_, e)| matches(e) && e.pinned) == pin);
            let list_ok = !folder || crate::explorer_pins::pinned_folders_checked()
                .is_some_and(|paths| paths.iter().any(|p| crate::pins::same_path(p, path)) == pin);
            if home_ok && list_ok { return Ok(true); }
        }
        Err(io::Error::new(io::ErrorKind::TimedOut, "Windows Quick access did not confirm the change"))
    }).unwrap_or(Ok(false))
}
