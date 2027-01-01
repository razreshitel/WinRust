//! Interactive-user enhancement preferences.
use windows_sys::Win32::{
    Foundation::{ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND},
    System::Registry::*,
};

const SUB: &str = r"Software\WinRust\Enhancements";
const KEY: &str = r"HKCU\Software\WinRust\Enhancements";
pub const DRAG_PREVIEWS: &str = "DragPreviews";

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

fn redirected() -> bool {
    std::env::var(crate::reg::SID_ENV).ok().is_some_and(|s| crate::reg::valid_sid(&s))
}

fn user_root<T>(access: u32, f: impl FnOnce(HKEY) -> Result<T, u32>) -> Result<T, u32> {
    crate::launch::with_user_rights(|| {
        let mut root = std::ptr::null_mut();
        let rc = unsafe { RegOpenCurrentUser(access, &mut root) };
        if rc != 0 { return Err(rc); }
        let result = f(root);
        unsafe { RegCloseKey(root); }
        result
    }).unwrap_or(Err(ERROR_ACCESS_DENIED))
}

fn read_at(root: HKEY, sub: &str, name: &str) -> Result<Option<u32>, u32> {
    let mut value = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let rc = unsafe { RegGetValueW(root, wide(sub).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&mut value as *mut u32).cast(), &mut size) };
    match rc {
        0 => Ok(Some(value)),
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(None),
        _ => Err(rc),
    }
}

fn set_at(root: HKEY, sub: &str, name: &str, value: u32) -> Result<(), u32> {
    let bytes = value.to_le_bytes();
    let rc = unsafe { RegSetKeyValueW(root, wide(sub).as_ptr(), wide(name).as_ptr(), REG_DWORD, bytes.as_ptr().cast(), bytes.len() as u32) };
    if rc == 0 { Ok(()) } else { Err(rc) }
}

fn delete_at(root: HKEY, sub: &str, name: &str) -> Result<(), u32> {
    let rc = unsafe { RegDeleteKeyValueW(root, wide(sub).as_ptr(), wide(name).as_ptr()) };
    match rc {
        0 | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
        _ => Err(rc),
    }
}

pub fn read(name: &str) -> Result<Option<u32>, u32> {
    if redirected() {
        let sid = std::env::var(crate::reg::SID_ENV).map_err(|_| ERROR_ACCESS_DENIED)?;
        return read_at(HKEY_USERS, &format!(r"{sid}\{SUB}"), name);
    }
    user_root(KEY_READ, |root| read_at(root, SUB, name))
}

pub fn get(name: &str, default: u32) -> u32 { read(name).ok().flatten().unwrap_or(default) }

pub fn set(name: &str, value: u32) -> bool {
    if redirected() { return crate::reg::set_dword(KEY, name, value); }
    user_root(KEY_WRITE, |root| set_at(root, SUB, name, value)).is_ok()
}

pub fn delete(name: &str) -> bool {
    if redirected() { return crate::reg::delete_value(KEY, name); }
    user_root(KEY_WRITE, |root| delete_at(root, SUB, name)).is_ok()
}

fn drag_enabled(value: Result<Option<u32>, u32>) -> bool {
    matches!(value, Ok(None | Some(1)))
}

pub fn drag_previews() -> bool { drag_enabled(read(DRAG_PREVIEWS)) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_default_and_explicit_off() {
        assert!(drag_enabled(Ok(None)));
        assert!(drag_enabled(Ok(Some(1))));
        assert!(!drag_enabled(Ok(Some(0))));
        assert!(!drag_enabled(Ok(Some(2))));
        assert!(!drag_enabled(Err(ERROR_ACCESS_DENIED)));
    }
}
