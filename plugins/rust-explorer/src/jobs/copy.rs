use super::*;
use super::volume::{BIG, FileIdentity, copy_file_owned, handle_identity, io_threads, long_path, separate_disks};
use super::under::Under;
use super::walk::{Entry, free_name_beside, is_folder_link, path_inside, walk_in_with};
use crate::exact as fs;
use std::{path::{Path, PathBuf}, sync::{Mutex, atomic::{AtomicBool, AtomicU64, Ordering::Relaxed}}};
use winrust_common::{t, tf};

/// Outcome of a copy that did not fail: finished, cancelled and rolled back (see `rollback`), or a
/// multi-item move cancelled during its final delete phase.
#[derive(Debug)]
pub(super) enum Copied {
    Moved(Vec<(PathBuf, PathBuf)>),
    Copies(Vec<crate::undo::copies::CopyRecord>),
    Cancelled,
    /// A move cancelled after the copy finished: `moved` items were already removed from the source and stay at the
    /// destination; every other item is still at its source and its destination copy was removed again.
    PartiallyMoved(Vec<(PathBuf, PathBuf)>),
}

#[derive(Debug)]
pub(super) struct MoveError {
    pub(super) message: String,
    pub(super) moved: Vec<(PathBuf, PathBuf)>,
}

impl From<String> for MoveError {
    fn from(message: String) -> Self { Self { message, moved: Vec::new() } }
}

#[derive(Debug)]
pub(super) struct CopyError {
    pub(super) message: String,
    pub(super) invalidate_undo: bool,
    pub(super) moved: Vec<(PathBuf, PathBuf)>,
}

/// Removes the copies a cancelled job made at the destination tops, for good, so when in doubt an item stays: a file
/// that does not match its source (someone else's, or changed since), a copy whose source is gone, and a folder that
/// still holds anything.
fn rollback(tops: &[(PathBuf, PathBuf)], entries: &[Entry], owned: &[Mutex<Option<FileIdentity>>]) {
    let under = Under::new(entries, tops.len());
    for (root, dst) in tops {
        for i in under.of(root) {
            let (src, _, size) = &entries[i];
            let Ok(relative) = src.strip_prefix(root) else { continue };
            let copy = if relative.as_os_str().is_empty() { dst.to_owned() } else { dst.join(relative) };
            undo_copy(src, &copy, size.is_none(), *owned[i].lock().unwrap_or_else(|e| e.into_inner()));
        }
    }
}

fn undo_copy(src: &Path, copy: &Path, dir: bool, owned: Option<FileIdentity>) {
    use std::os::windows::{fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::*;
    let Some(owned) = owned else { return };
    let Ok(file) = std::fs::OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES | 0x10000)
        .share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(fs::exact(copy)) else { return };
    if handle_identity(file.as_raw_handle() as _) != Some(owned)
        || !file.metadata().is_ok_and(|m| m.is_dir() == dir && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0) { return; }
    if (!dir && changed_since_copy(src, copy)) || fs::metadata(src).is_err() { return; }
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    let handle = file.as_raw_handle() as _;
    if unsafe { SetFileInformationByHandle(handle, FileDispositionInfo, (&raw const info).cast(), size_of::<FILE_DISPOSITION_INFO>() as u32) } == 0 {
        let info = FILE_DISPOSITION_INFO_EX { Flags: FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE };
        unsafe { SetFileInformationByHandle(handle, FileDispositionInfoEx, (&raw const info).cast(), size_of::<FILE_DISPOSITION_INFO_EX>() as u32); }
    }
}

/// Removes the sources of a cross-volume move whose copy phase finished, one top-level item at a time.
/// Only what was copied is removed: a file that arrived or grew during the copy stays, with its folders.
/// Cancel (and Pause) are checked before each top-level item, so a move with several items stops at the next item
/// boundary. On cancel the items already removed from the source stay moved at the destination (and are returned
/// as undoable), while the remaining items stay at their source and the copies made for them at the destination are
/// removed again, so nothing stays duplicated.
fn finish_move(tops: &[(PathBuf, PathBuf)], entries: &[Entry], p: &Progress, owned: &[Mutex<Option<FileIdentity>>]) -> Result<Copied, MoveError> {
    finish_move_with_owned(tops, entries, p, || p.wait(), owned)
}

/// `remove_file` / `remove_dir` that also takes read-only items.
#[allow(clippy::permissions_set_readonly_false)] // Windows only: it clears the read-only attribute
pub(super) fn remove_entry(p: &Path, dir: bool) -> std::io::Result<()> {
    let remove = || if dir { fs::remove_dir(p) } else { fs::remove_file(p) };
    remove().or_else(|e| {
        if e.kind() != std::io::ErrorKind::PermissionDenied { return Err(e); }
        let mut perm = fs::symlink_metadata(p)?.permissions();
        perm.set_readonly(false);
        fs::set_permissions(p, perm)?;
        remove()
    })
}

/// A size or time mismatch can rule out a copy (allow 2 s for FAT rounding, #2571).
/// Even identical timestamps can survive an edit, so compare bytes before deleting either file.
pub(super) fn changed_since_copy(src: &Path, copy: &Path) -> bool {
    let a = match fs::metadata(src) {
        Ok(a) => a,
        Err(e) => return e.kind() != std::io::ErrorKind::NotFound,
    };
    let Ok(b) = fs::metadata(copy) else { return true };
    if a.len() != b.len() { return true; }
    if let (Ok(x), Ok(y)) = (a.modified(), b.modified()) {
        if x.duration_since(y).unwrap_or_else(|e| e.duration()) > std::time::Duration::from_secs(2) { return true; }
    }
    !same_bytes(src, copy, a.len()).and_then(|same| if same { same_streams(src, copy) } else { Ok(false) }).unwrap_or(false)
}

fn named_streams(path: &Path) -> std::io::Result<std::collections::BTreeMap<Vec<u16>, u64>> {
    use std::{io, os::windows::io::AsRawHandle};
    use windows_sys::Win32::{Foundation::{ERROR_HANDLE_EOF, INVALID_HANDLE_VALUE}, Storage::FileSystem::*};
    // winnt.h: volume capability for named data streams.
    const FILE_NAMED_STREAMS: u32 = 0x0004_0000;
    let file = fs::File::open(path)?;
    let mut flags = 0;
    if unsafe { GetVolumeInformationByHandleW(file.as_raw_handle() as _, std::ptr::null_mut(), 0, std::ptr::null_mut(),
        std::ptr::null_mut(), &mut flags, std::ptr::null_mut(), 0) } != 0 && flags & FILE_NAMED_STREAMS == 0 {
        return Ok(Default::default());
    }
    let mut data = WIN32_FIND_STREAM_DATA::default();
    let wide = long_path(path);
    let find = unsafe { FindFirstStreamW(wide.as_ptr(), FindStreamInfoStandard, (&raw mut data).cast(), 0) };
    if find == INVALID_HANDLE_VALUE {
        let e = io::Error::last_os_error();
        return if e.raw_os_error() == Some(ERROR_HANDLE_EOF as i32) { Ok(Default::default()) } else { Err(e) };
    }
    let mut streams = std::collections::BTreeMap::new();
    let result = loop {
        let name = &data.cStreamName[..data.cStreamName.iter().position(|&c| c == 0).unwrap_or(data.cStreamName.len())];
        if !name.iter().copied().eq("::$DATA".encode_utf16()) {
            streams.insert(name.to_vec(), data.StreamSize as u64);
        }
        if unsafe { FindNextStreamW(find, (&raw mut data).cast()) } == 0 {
            let e = io::Error::last_os_error();
            break if e.raw_os_error() == Some(ERROR_HANDLE_EOF as i32) { Ok(streams) } else { Err(e) };
        }
    };
    unsafe { FindClose(find); }
    result
}

fn same_streams(a: &Path, b: &Path) -> std::io::Result<bool> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    let sa = named_streams(a)?;
    if sa != named_streams(b)? { return Ok(false); }
    let stream = |path: &Path, name: &[u16]| {
        let mut p = fs::exact(path).as_os_str().to_owned();
        p.push(OsString::from_wide(name));
        PathBuf::from(p)
    };
    for (name, len) in sa {
        if !same_bytes(&stream(a, &name), &stream(b, &name), len)? { return Ok(false); }
    }
    Ok(true)
}

fn same_bytes(a: &Path, b: &Path, len: u64) -> std::io::Result<bool> {
    use std::io::Read;
    let (mut a, mut b) = (fs::File::open(a)?, fs::File::open(b)?);
    let chunk = len.clamp(1, 1 << 16) as usize;
    let (mut x, mut y) = (vec![0; chunk], vec![0; chunk]);
    loop {
        let n = a.read(&mut x)?;
        if n == 0 { return Ok(b.read(&mut y)? == 0); }
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] { return Ok(false); }
    }
}

/// Removes from the source what was copied to `dst`; what could not be removed goes into `left`.
/// Returns `true` when every walked entry under `root` was removed (or already gone).
fn remove_copied(root: &Path, dst: &Path, under: &Under, entries: &[Entry], left: &mut Vec<(PathBuf, std::io::Error)>) -> bool {
    let before = left.len();
    // A skipped descendant splits a top-level move into smaller complete subtrees.
    // Match source paths, including when the destination got a free name.
    for (src, _, size) in under.of(root).into_iter().map(|i| &entries[i]) {
        let Ok(relative) = src.strip_prefix(root) else { continue };
        let copy = if relative.as_os_str().is_empty() { dst.to_owned() } else { dst.join(relative) };
        let r = if size.is_some() && changed_since_copy(src, &copy) {
            Err(std::io::Error::other(t!("файл изменился во время копирования", "the file changed while it was being copied", ar: "تغيّر الملف أثناء نسخه", ja: "コピー中にファイルが変更されました", pt: "o arquivo mudou durante a cópia", zh: "文件在复制过程中发生了变化", es: "el archivo cambió durante la copia", de: "die Datei wurde während des Kopierens geändert", fr: "le fichier a changé pendant la copie", tr: "dosya kopyalanırken değişti", tw: "檔案在複製期間已變更", uk: "файл змінився під час копіювання", pl: "plik zmienił się podczas kopiowania")))
        } else {
            remove_entry(src, size.is_none())
        };
        if let Err(e) = r {
            if e.kind() != std::io::ErrorKind::NotFound { left.push((src.clone(), e)); }
        }
    }
    left.len() == before
}

#[cfg(test)]
pub(super) fn finish_move_with(tops: &[(PathBuf, PathBuf)], entries: &[Entry], p: &Progress, wait: impl FnMut() -> bool) -> Result<Copied, MoveError> {
    let owned: Vec<_> = entries.iter().map(|(src, _, _)| {
        let path = tops.iter().find_map(|(root, dst)| src.strip_prefix(root).ok().map(|relative| {
            if relative.as_os_str().is_empty() { dst.clone() } else { dst.join(relative) }
        }));
        Mutex::new(path.and_then(|path| crate::desk::rename_entry(&path).map(|(_, id)| id)))
    }).collect();
    finish_move_with_owned(tops, entries, p, wait, &owned)
}

fn finish_move_with_owned(tops: &[(PathBuf, PathBuf)], entries: &[Entry], p: &Progress, mut wait: impl FnMut() -> bool, owned: &[Mutex<Option<FileIdentity>>]) -> Result<Copied, MoveError> {
    let mut left = Vec::new();
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut cancelled = false;
    let under = Under::new(entries, tops.len());
    for (i, (src, dst)) in tops.iter().enumerate() {
        if !wait() {
            rollback(&tops[i..], entries, owned);
            cancelled = true;
            break;
        }
        p.set_current(src);
        if remove_copied(src, dst, &under, entries, &mut left) {
            moved.push((src.clone(), dst.clone()));
        }
    }
    if let Some((path, e)) = left.first() {
        let message = tf!("Скопировано, но не удалось удалить {}: {}", "Copied, but {} could not be removed: {}", ar: "نُسخ، لكن تعذرت إزالة {}: {}", ja: "コピーしましたが、{} を削除できませんでした: {}", pt: "Copiado, mas não foi possível remover {}: {}", zh: "已复制，但无法删除 {}：{}", es: "Copiado, pero no se pudo eliminar {}: {}", de: "Kopiert, aber {} konnte nicht entfernt werden: {}", fr: "Copié, mais impossible de supprimer {} : {}", tr: "Kopyalandı, ancak {} kaldırılamadı: {}", tw: "已複製，但無法刪除 {}：{}", uk: "Скопійовано, але не вдалося видалити {}: {}", pl: "Skopiowano, ale nie udało się usunąć {}: {}", path.display(), e);
        return Err(MoveError { message, moved });
    }
    if cancelled {
        return Ok(if moved.is_empty() { Copied::Cancelled } else { Copied::PartiallyMoved(moved) });
    }
    Ok(Copied::Moved(moved))
}

fn keep_attributes(src: &Path, dst: &Path) {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::*;
    let Ok(m) = fs::metadata(src) else { return };
    let marks = m.file_attributes() & (FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM);
    if marks != 0 {
        unsafe { SetFileAttributesW(long_path(dst).as_ptr(), marks) };
    }
}

pub(super) fn copy_now(from: &[PathBuf], to: &Path, then_delete: bool, p: &Progress) -> Result<Copied, CopyError> {
    let mutated = AtomicBool::new(false);
    let result = (|| -> Result<Copied, MoveError> {
    let mut entries = vec![];
    let mut tops = Vec::new();
    let mut taken = std::collections::HashSet::new();
    if then_delete {
        let to_c = fs::canonicalize(to).map_err(|e| format!("{}: {e}", to.display()))?;
        for src in from {
            let src_c = fs::canonicalize(src).map_err(|e| format!("{}: {e}", src.display()))?;
            if path_inside(&to_c, &src_c) {
                return Err(tf!("Нельзя переместить {} в себя или свою подпапку", "Cannot move {} into itself or its subfolder", ar: "لا يمكن نقل {} إلى نفسه أو إلى مجلده الفرعي", ja: "{} を自身またはサブフォルダーに移動できません", pt: "Não é possível mover {} para dentro de si mesmo ou de uma subpasta", zh: "无法将 {} 移动到其自身或其子文件夹中", es: "No se puede mover {} dentro de sí mismo o de una subcarpeta", de: "{} kann nicht in sich selbst oder einen Unterordner verschoben werden", fr: "Impossible de déplacer {} dans lui-même ou un sous-dossier", tr: "{} kendisinin veya alt klasörünün içine taşınamaz", tw: "無法將 {} 移動至其自身或其子資料夾中", uk: "Не можна перемістити {} до себе або у свою підтеку", pl: "Nie można przenieść {} do niego samego ani do jego podfolderu", src.display()).into());
            }
        }
    }
    let mut skipped_link: Option<PathBuf> = None;
    for src in from {
        if !p.wait() { return Ok(Copied::Cancelled); }
        let name = src.file_name().ok_or_else(|| format!("{}: no name", src.display()))?.to_string_lossy().into_owned();
        let top = free_name_beside(to, &name, fs::is_dir(src), &mut taken);
        tops.push((src.clone(), top.clone()));
        walk_in_with(src, PathBuf::from(top.file_name().unwrap()), &mut entries, Some(&p.cancel), false, Some(&mut skipped_link)).map_err(|e| format!("{}: {e}", src.display()))?;
        if !p.wait() { return Ok(Copied::Cancelled); }
    }
    p.total_files.store(entries.iter().filter(|e| e.2.is_some()).count() as u64, Relaxed);
    p.total_bytes.store(entries.iter().filter_map(|e| e.2).sum(), Relaxed);
    let tracker = crate::undo::copies::Tracker::default();
    // A planned destination can be taken by another program, even with identical bytes.
    // Only undo successful creates, in reverse walk order so children go first.
    let created: Vec<_> = entries.iter().map(|_| Mutex::new(None)).collect();
    let cancel_copy = || {
        for ((src, rel, size), made) in entries.iter().zip(&created).rev() {
            undo_copy(src, &to.join(rel), size.is_none(), *made.lock().unwrap_or_else(|e| e.into_inner()));
        }
        Ok(Copied::Cancelled)
    };
    for (i, (_, rel, size)) in entries.iter().enumerate() {
        if !p.wait() { return cancel_copy(); }
        if size.is_none() {
            let dst = to.join(rel);
            fs::create_dir(&dst).map_err(|e| format!("{}: {e}", dst.display()))?;
            *created[i].lock().unwrap_or_else(|e| e.into_inner()) = crate::desk::rename_entry(&dst).map(|(_, id)| id);
            if !then_delete { tracker.copied(rel, &dst); }
            mutated.store(true, Relaxed);
        }
    }
    let mut files: Vec<_> = (0..entries.len()).filter(|&i| entries[i].2.is_some()).collect();
    files.sort_by_key(|&i| std::cmp::Reverse(entries[i].2)); // big ones first: the small ones fill the gaps at the end
    let threads = io_threads(from, Some(to));
    let separate_ssds = threads == 8; // io_threads gives 8 only when both ends are different SSDs
    let next = AtomicU64::new(0);
    let errors: Mutex<Vec<String>> = Mutex::new(vec![]);
    let skipped = Mutex::new(std::collections::HashSet::new());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                background_io(); // the copy threads themselves, not only the job thread, must yield the disks
                while p.wait() {
                    let Some(&i) = files.get(next.fetch_add(1, Relaxed) as usize) else { break; };
                    if !p.wait() { break; }
                    let e = &entries[i];
                    p.set_current(&e.1);
                    let dst = to.join(&e.1);
                    // a move stays with the cache: it reads the whole copy back before the source goes
                    let unbuffered = separate_ssds || (!then_delete && e.2.unwrap() >= BIG && separate_disks(&e.0, to));
                    let mut owned = None;
                    match p.run_item(&e.0, || copy_file_owned(&e.0, &dst, e.2.unwrap(), unbuffered, p, &mut owned)) {
                        Ok(true) => {
                            *created[i].lock().unwrap_or_else(|e| e.into_inner()) = owned;
                            mutated.store(true, Relaxed);
                            if !then_delete { tracker.copied(&e.1, &dst); }
                            _ = p.files.fetch_add(1, Relaxed);
                        }
                        Ok(false) => {
                            skipped.lock().unwrap_or_else(|e| e.into_inner()).insert(e.0.clone());
                            p.total_bytes.fetch_sub(e.2.unwrap(), Relaxed);
                            p.total_files.fetch_sub(1, Relaxed);
                        }
                        Err(_) if p.cancelled() => (),
                        Err(err) => {
                            if fs::symlink_metadata(&dst).is_ok() { mutated.store(true, Relaxed); } // a partial file may remain
                            errors.lock().unwrap_or_else(|e| e.into_inner()).push(format!("{}: {err}", e.0.display()));
                        }
                    }
                }
            });
        }
    });
    if p.cancelled() { return cancel_copy(); }
    let errors = errors.into_inner().unwrap();
    if !errors.is_empty() {
        let more = if errors.len() > 5 { tf!("\n… и ещё {}", "\n… and {} more", ar: "\n… و{} أخرى", ja: "\n… ほか {} 件", pt: "\n… e mais {}", zh: "\n… 还有 {} 个", es: "\n… y {} más", de: "\n… und {} weitere", fr: "\n… et {} de plus", tr: "\n… ve {} tane daha", tw: "\n… 還有 {} 個", uk: "\n… і ще {}", pl: "\n… i jeszcze {}", errors.len() - 5) } else { String::new() };
        let kept = if then_delete { t!("\nИз источника ничего не удалено.", "\nNothing was deleted from the source.", ar: "\nلم يُحذف شيء من المصدر.", ja: "\nコピー元からは何も削除されていません。", pt: "\nNada foi excluído da origem.", zh: "\n源位置未删除任何内容。", es: "\nNo se eliminó nada del origen.", de: "\nAus der Quelle wurde nichts gelöscht.", fr: "\nRien n’a été supprimé de la source.", tr: "\nKaynaktan hiçbir şey silinmedi.", tw: "\n來源未刪除任何項目。", uk: "\nІз джерела нічого не видалено.", pl: "\nNic nie usunięto ze źródła.") } else { "" };
        return Err(tf!("Не скопировано файлов: {}\n{}{}{}", "{} file(s) were not copied:\n{}{}{}", ar: "لم تُنسخ {} من الملفات:\n{}{}{}", ja: "{} 個のファイルをコピーできませんでした:\n{}{}{}", pt: "{} arquivo(s) não copiado(s):\n{}{}{}", zh: "{} 个文件未复制：\n{}{}{}", es: "{} archivo(s) sin copiar:\n{}{}{}", de: "{} Datei(en) nicht kopiert:\n{}{}{}", fr: "{} fichier(s) non copié(s) :\n{}{}{}", tr: "{} dosya kopyalanmadı:\n{}{}{}", tw: "{} 個檔案未複製：\n{}{}{}", uk: "Не скопійовано файлів: {}\n{}{}{}", pl: "Nieskopiowane pliki: {}:\n{}{}{}", errors.len(), errors[..errors.len().min(5)].join("\n"), more, kept).into());
    }
    let skipped = skipped.into_inner().unwrap();
    tops.retain(|(src, _)| !skipped.contains(src));
    if then_delete {
        if !p.wait() { return cancel_copy(); }
        if let Some(l) = skipped_link.or_else(|| from.iter().find(|s| is_folder_link(s)).cloned()) {
            return Err((tf!("Скопировано, но ссылки на папки не переносятся: {}", "Copied, but folder links are not moved: {}", ar: "نُسخ، لكن روابط المجلدات لا تُنقل: {}", ja: "コピーしましたが、フォルダー リンクは移動されません: {}", pt: "Copiado, mas links de pasta não são movidos: {}", zh: "已复制，但文件夹链接不会移动：{}", es: "Copiado, pero los vínculos a carpetas no se mueven: {}", de: "Kopiert, aber Ordnerverknüpfungen werden nicht verschoben: {}", fr: "Copié, mais les liens de dossier ne sont pas déplacés : {}", tr: "Kopyalandı, ancak klasör bağlantıları taşınmaz: {}", tw: "已複製，但資料夾連結不會移動：{}", uk: "Скопійовано, але посилання на теки не переносяться: {}", pl: "Skopiowano, ale łącza do folderów nie są przenoszone: {}", l.display()) + t!("\nИз источника ничего не удалено.", "\nNothing was deleted from the source.", ar: "\nلم يُحذف شيء من المصدر.", ja: "\nコピー元からは何も削除されていません。", pt: "\nNada foi excluído da origem.", zh: "\n源位置未删除任何内容。", es: "\nNo se eliminó nada del origen.", de: "\nAus der Quelle wurde nichts gelöscht.", fr: "\nRien n’a été supprimé de la source.", tr: "\nKaynaktan hiçbir şey silinmedi.", tw: "\n來源未刪除任何項目。", uk: "\nІз джерела нічого не видалено.", pl: "\nNic nie usunięto ze źródła.")).into());
        }
    }
    // hidden / system / read-only marks of the folders (files keep theirs through CopyFileExW)
    for (src, rel, _) in entries.iter().filter(|e| e.2.is_none()) {
        keep_attributes(src, &to.join(rel));
    }
    if then_delete {
        if !skipped.is_empty() {
            // Keep every ancestor of a skipped file. Only complete siblings may be
            // removed from the source or recorded as a move for Undo.
            let keep: std::collections::HashSet<_> = skipped.iter().flat_map(|p| p.ancestors()).collect();
            tops.retain(|(src, _)| !keep.contains(src.as_path()));
            for (src, rel, _) in &entries {
                if !keep.contains(src.as_path()) && src.parent().is_some_and(|parent| keep.contains(parent))
                    && rel.components().count() > 1 {
                    tops.push((src.clone(), to.join(rel)));
                }
            }
        }
        return finish_move(&tops, &entries, p, &created);
    }
    Ok(Copied::Copies(tracker.finish(tops)))
    })();
    result.map_err(|MoveError { message, moved }| CopyError { message, invalidate_undo: mutated.load(Relaxed), moved })
}

#[cfg(test)]
mod stream_tests {
    use super::*;
    #[test]
    fn alternate_streams_must_match_before_source_deletion() {
        let dir = std::env::temp_dir().join(format!("rx-stream-copy-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let a = dir.join("a");
        let b = dir.join("b");
        std::fs::write(&a, "same").unwrap();
        std::fs::write(&b, "same").unwrap();
        let stream = |p: &Path| { let mut n = p.as_os_str().to_owned(); n.push(":fixture"); n };
        std::fs::write(stream(&a), "new").unwrap();
        std::fs::write(stream(&b), "old").unwrap();
        assert!(changed_since_copy(&a, &b));
        std::fs::write(stream(&b), "new").unwrap();
        assert!(!changed_since_copy(&a, &b));
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod ownership_tests {
    use super::*;
    #[test]
    fn cancellation_keeps_same_name_same_bytes_replacement() {
        let dir = std::env::temp_dir().join(format!("rx-owned-copy-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let src = dir.join("src");
        let dst = dir.join("dst");
        std::fs::write(&src, "same").unwrap();
        let mut owned = None;
        copy_file_owned(&src, &dst, 4, false, &Progress::new(String::new()), &mut owned).unwrap();
        assert!(owned.is_some());
        std::fs::rename(&dst, dir.join("old")).unwrap();
        std::fs::copy(&src, &dst).unwrap();
        undo_copy(&src, &dst, false, owned);
        assert!(dst.exists());
        undo_copy(&src, &dir.join("old"), false, owned);
        assert!(!dir.join("old").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
