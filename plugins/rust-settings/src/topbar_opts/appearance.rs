//! Saved appearance controls.
use super::{reload_topbar, sections::ch};
use crate::*;
use std::{cell::Cell, io, path::PathBuf};
use winrust_common::{style as st, user_fs};

#[derive(Clone)]
pub(crate) enum Action {
    Save, ImportFile, ExportFile, ImportCode, Apply(String), Share(String), Rename(String), Delete(String), Fixed, Backup, Restore,
}

thread_local! { static SCOPE: Cell<usize> = const { Cell::new(0) }; }

fn locked() -> bool { winrust_common::policy::read_shell_policy().no_set_taskbar }

fn item(label: &str, value: &str, action: Action) -> Row {
    Row::Item(label.into(), value.into(), Cmd::BarAppearance(action))
}

pub(super) fn rows() -> Vec<Row> {
    let pair=st::windows_looks();
    let mut rows=vec![Row::Header(t!("Как в Windows", "Follow Windows").into()), ch::<40>(t!("Светлый", "Light")), ch::<41>(t!("Тёмный", "Dark"))];
    if pair != st::WindowsLooks::default() { rows.push(item(t!("Использовать постоянный вид", "Use the fixed look"),"",Action::Fixed)); }
    rows.push(Row::Header(t!("Сохранённые виды", "Saved looks").into()));
    rows.push(item(t!("Сохранить текущий вид", "Save current look"),"",Action::Save));
    rows.push(item(t!("Сохранить виды в файл…", "Export the looks to a file…"),"",Action::ExportFile));
    rows.push(item(t!("Добавить виды из файла…", "Import looks from a file…"),"",Action::ImportFile));
    rows.push(item(t!("Импортировать вид из кода", "Import a look from code"),"",Action::ImportCode));
    for look in st::themes() {
        let name=look.name;
        rows.push(Row::Header(name.clone()));
        rows.push(item(t!("Применить", "Apply"),look.style.title(),Action::Apply(name.clone())));
        rows.push(item(t!("Поделиться", "Share"),"",Action::Share(name.clone())));
        rows.push(item(t!("Переименовать", "Rename"),"",Action::Rename(name.clone())));
        rows.push(item(t!("Удалить", "Delete"),"",Action::Delete(name)));
    }
    rows.extend([
        Row::Header(t!("Резервная копия панели", "Bar backup").into()),
        Row::Info(t!("Размер панели, значков, непрозрачность, край, автоскрытие", "Bar size, icon size, opacity, edge and auto-hide").into(),String::new()),
        item(t!("Экспорт в новый файл", "Export to a new file"),"",Action::Backup),
        ch::<42>(t!("Восстановить", "Restore scope")),
        item(t!("Восстановить из файла", "Restore from file"),"",Action::Restore),
    ]);
    rows
}

fn looks(list: &[st::Theme]) -> Vec<(String, String)> {
    let mut choices=vec![(String::new(),t!("Выбрать…", "Choose:").into())];
    choices.extend(list.iter().map(|t| (t.name.clone(),t.name.clone())));
    choices.extend(st::ALL.iter().copied().map(|s| (st::WindowsLooks::builtin_key(s),s.title().into())));
    choices
}

pub(super) fn choices(id: u8) -> (Vec<String>, Option<usize>) {
    if id==42 { return (vec![t!("Все", "All").into(),t!("Вид", "Appearance").into(),t!("Положение", "Placement").into()],Some(SCOPE.get())); }
    let pair=st::windows_looks();
    let current=if id==40 { &pair.light } else { &pair.dark };
    let list=looks(&st::themes());
    let index=list.iter().position(|(key,_)| key==current);
    (list.into_iter().map(|(_,label)| label).collect(),index)
}

pub(super) fn choose(owner: HWND, id: u8, i: usize) {
    if id==42 { if i<=2 { SCOPE.set(i); } return; }
    if locked() { return; }
    let list=looks(&st::themes());
    let Some((key,_))=list.get(i) else { return };
    let mut pair=st::windows_looks();
    if id==40 { pair.light=key.clone(); } else { pair.dark=key.clone(); }
    if let Err(e)=st::set_windows_looks(&pair) { unsafe { error_box(owner,&e.to_string()); } }
    reload_topbar(0);
}

fn error(e: io::Error) -> String { format!("{}: {e}",t!("Ошибка", "Operation failed")) }
fn get(name: &str) -> io::Result<st::Theme> { st::themes().into_iter().find(|t| t.name==name).ok_or(io::ErrorKind::NotFound.into()) }

pub(crate) fn import_code(s: &str) -> Result<(), String> {
    if locked() { return Err(t!("Изменение настроек запрещено", "Settings are locked").into()); }
    let Some(mut look)=st::Theme::from_share_code(s) else { return Err(t!("Это не код вида WinRust", "This is not a WinRust look code").into()) };
    let mut list=st::themes();
    let clean=st::clean_look_name(&look.name);
    look.name=st::unique_look_name(&list,if clean.is_empty() { t!("Импортированный вид", "Imported look") } else { &clean });
    list.push(look);
    st::try_save_themes(&list).map_err(error)?;
    reload_topbar(0);
    Ok(())
}

pub(crate) fn rename(name: &str, replacement: &str) -> Result<(), String> {
    if locked() { return Err(t!("Изменение настроек запрещено", "Settings are locked").into()); }
    st::rename_saved_look(name,replacement).map_err(error)?;
    reload_topbar(0);
    Ok(())
}

unsafe fn file(owner: HWND, save: bool, snapshot: bool) -> Option<PathBuf> {
    unsafe {
        use windows_sys::Win32::UI::Controls::Dialogs::*;
        let (filter,ext,name)=if snapshot {
            ("WinRust (*.wrbar)\0*.wrbar\0", "wrbar", "WinRust.wrbar")
        } else { ("Text (*.txt)\0*.txt\0All files (*.*)\0*.*\0", "txt", "WinRust looks.txt") };
        let mut buf=vec![0u16;32768];
        if save { let name=wide(name); buf[..name.len()].copy_from_slice(&name); }
        let filter=wide(filter);
        let ext=wide(ext);
        let mut ofn: OPENFILENAMEW=std::mem::zeroed();
        ofn.lStructSize=size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner=owner;
        ofn.lpstrFilter=filter.as_ptr();
        ofn.lpstrFile=buf.as_mut_ptr();
        ofn.nMaxFile=buf.len() as u32;
        ofn.lpstrDefExt=ext.as_ptr();
        ofn.Flags=OFN_NOCHANGEDIR|OFN_PATHMUSTEXIST|if save { if snapshot { 0 } else { OFN_OVERWRITEPROMPT } } else { OFN_FILEMUSTEXIST };
        if (if save { GetSaveFileNameW(&mut ofn) } else { GetOpenFileNameW(&mut ofn) })==0 { return None; }
        use std::os::windows::ffi::OsStringExt;
        let end=buf.iter().position(|&v| v==0)?;
        Some(std::ffi::OsString::from_wide(&buf[..end]).into())
    }
}

unsafe fn copy(owner: HWND, value: &str) -> bool {
    unsafe {
        use windows_sys::Win32::{System::{DataExchange::*, Memory::*}, Foundation::GlobalFree};
        const UNICODE: u32=13;
        let text=wide(value);
        let n=text.len()*2;
        let block=GlobalAlloc(GMEM_MOVEABLE,n);
        if block.is_null() { return false; }
        let dst=GlobalLock(block);
        if dst.is_null() { GlobalFree(block); return false; }
        std::ptr::copy_nonoverlapping(text.as_ptr().cast::<u8>(),dst.cast::<u8>(),n);
        GlobalUnlock(block);
        if OpenClipboard(owner)==0 { GlobalFree(block); return false; }
        let ok=EmptyClipboard()!=0 && !SetClipboardData(UNICODE,block.cast()).is_null();
        if !ok { GlobalFree(block); }
        CloseClipboard();
        ok
    }
}

unsafe fn confirm(owner: HWND, message: &str) -> bool {
    unsafe {
        MessageBoxW(owner,wide(message).as_ptr(),wide(t!("Сохранённые виды", "Saved looks")).as_ptr(),MB_YESNO|MB_DEFBUTTON2)==IDYES
    }
}

unsafe fn error_box(owner: HWND, message: &str) { unsafe { MessageBoxW(owner,wide(message).as_ptr(),wide(t!("Ошибка", "Operation failed")).as_ptr(),MB_ICONERROR); } }

pub(crate) unsafe fn run(owner: HWND, action: Action) -> Option<String> {
    unsafe {
        if locked() && !matches!(&action,Action::ExportFile|Action::Share(_)|Action::Backup) { return Some(t!("Изменение настроек запрещено", "Settings are locked").into()); }
        let mutate=!matches!(&action, Action::ExportFile|Action::Share(_)|Action::Backup|Action::Rename(_)|Action::ImportCode);
        let result: io::Result<String>=(|| {
            Ok(match action {
                Action::Save => {
                    let mut list=st::themes();
                    let n=(1..).find(|n| !list.iter().any(|t| t.name==format!("Look {n}"))).unwrap_or(1);
                    list.push(st::Theme::current(&format!("Look {n}")));
                    st::try_save_themes(&list)?;
                    t!("Сохранённые виды", "Saved looks").into()
                }
                Action::Apply(name) => {
                    let look=get(&name)?;
                    look.apply();
                    let actual=st::Theme::current("");
                    if actual.style!=look.style || actual.colors!=look.colors || actual.opacity!=look.opacity { return Err(io::Error::other("Look was not applied")); } t!("Вид применён", "Look applied").into() }
                Action::Share(name) => {
                    let mut theme=get(&name)?;
                    let now=st::Theme::current("");
                    let overlay=theme.colors.iter().any(|&c| c!=u32::MAX)||theme.opacity!=100;
                    if theme.colors==now.colors&&theme.opacity==now.opacity&&(theme.style==now.style||overlay) { theme.style=now.style; }
                    if !copy(owner,&theme.share_code()) { return Err(io::Error::other("Clipboard unavailable")); }
                    t!("Скопировано", "Copied").into()
                }
                Action::Rename(name) => { get(&name)?; open_prompt(owner,Prompt::AppearanceRename(name)); return Ok(String::new()); }
                Action::ImportCode => { open_prompt(owner,Prompt::AppearanceImport); return Ok(String::new()); }
                Action::Delete(name) => {
                    if !confirm(owner,&format!("{}\n{}",t!("Удалить сохранённый вид?", "Delete saved look?"),name)) { return Ok(String::new()); }
                    let mut list=st::themes();
                    let index=list.iter().position(|t| t.name==name).ok_or(io::ErrorKind::NotFound)?;
                    list.remove(index);
                    st::try_save_themes(&list)?;
                    t!("Вид удалён", "Look deleted").into()
                }
                Action::Fixed => { st::set_windows_looks(&st::WindowsLooks::default())?; t!("Использовать постоянный вид", "Use the fixed look").into() }
                Action::ExportFile => {
                    let list=st::themes();
                    if list.is_empty() { return Ok(t!("\u{041d}\u{0435}\u{0447}\u{0435}\u{0433}\u{043e} \u{044d}\u{043a}\u{0441}\u{043f}\u{043e}\u{0440}\u{0442}\u{0438}\u{0440}\u{043e}\u{0432}\u{0430}\u{0442}\u{044c}", "Nothing to export yet - save a look first").into()); }
                    let Some(path)=file(owner,true,false) else { return Ok(String::new()) };
                    user_fs::write(&path,st::themes_text(&list))?;
                    t!("Файл сохранён", "File saved").into()
                }
                Action::ImportFile => {
                    let Some(path)=file(owner,false,false) else { return Ok(String::new()) };
                    let mut list=st::themes();
                    if st::merge_looks(&mut list,st::read_looks_file(&path)?)==0 { return Ok(t!("В файле нет новых видов", "No new looks in the file").into()); }
                    st::try_save_themes(&list)?;
                    t!("Импортированный вид", "Imported look").into()
                }
                Action::Backup => {
                    let Some(path)=file(owner,true,true) else { return Ok(String::new()) };
                    let path=st::bar_snapshot::export(&path)?;
                    format!("{}: {}", t!("Файл сохранён", "File saved"),path.display())
                }
                Action::Restore => {
                    let Some(path)=file(owner,false,true) else { return Ok(String::new()) };
                    if !confirm(owner,t!("Сохранить текущие параметры и восстановить выбранные?", "Back up current settings and restore the selection?")) { return Ok(String::new()); }
                    let backup=st::bar_snapshot::restore(&path,SCOPE.get())?;
                    format!("{}: {}",t!("Резервная копия панели", "Bar backup"),backup.display())
                }
            })
        })();
        if mutate && result.as_ref().is_ok_and(|s| !s.is_empty()) { reload_topbar(0); }
        match result { Ok(s) if s.is_empty()=>None, Ok(s)=>Some(s), Err(e)=>Some(error(e)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_and_builtin_keys_are_distinct() {
        let saved=st::Theme { name:"Win11 Light".into(), style:st::Style::Normal, colors:[u32::MAX;8], opacity:90 };
        let values=looks(std::slice::from_ref(&saved));
        assert_eq!(values[0].0, "");
        assert_eq!(values[1].0,saved.name);
        let built=st::WindowsLooks::builtin_key(st::Style::Win11Light);
        assert!(values.iter().any(|(key,_)| key==&built));
        assert_ne!(values[1].0,built);
    }
}
