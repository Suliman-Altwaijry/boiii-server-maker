//! File helpers: a folder copy that recreates junctions instead of following
//! them, and zip extraction.

use crate::error::{io_ctx, Error, Result};
use serde::de::DeserializeOwned;
use std::ffi::c_void;
use std::fs;
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{
    CopyFileExW, GetDiskFreeSpaceExW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// Opens a file for this program alone, as a sign to other programs. Windows
/// takes it back by itself when the program ends or crashes.
pub fn open_alone(path: &Path) -> std::io::Result<fs::File> {
    fs::File::options().write(true).create(true).truncate(false).share_mode(0).open(path)
}

/// Longer than a piece of work takes. After that the other one hangs: go on
/// without it.
const OTHERS_TURN: Duration = Duration::from_secs(60);

/// Work that never overlaps, neither in this program nor with another one,
/// such as a window and `bsm`. It ends when this goes out of scope.
pub struct Alone {
    _file: Option<fs::File>,
    _here: MutexGuard<'static, ()>,
}

/// Waits for the turn: `here` stands for this program, the file for all.
pub fn one_at_a_time(here: &'static Mutex<()>, lock_file: &Path) -> Alone {
    let here = here.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    Alone { _file: open_in_turn(lock_file, OTHERS_TURN, &|| {}), _here: here }
}

/// Opens the file alone as soon as nobody else has it. None: go on without
/// it, after `patience`. `waits` is called if there is somebody to wait for.
pub fn open_in_turn(path: &Path, patience: Duration, waits: &dyn Fn()) -> Option<fs::File> {
    let deadline = Instant::now() + patience;
    let mut said = false;
    loop {
        match open_alone(path) {
            Ok(file) => return Some(file),
            Err(e) if in_use(&e) && Instant::now() < deadline => {
                if !std::mem::replace(&mut said, true) {
                    waits();
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(_) => return None,
        }
    }
}

/// True if a file could not be opened because another program has it open.
pub fn in_use(e: &std::io::Error) -> bool {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    e.raw_os_error() == Some(ERROR_SHARING_VIOLATION)
}

/// Writes a file in one step: whoever reads it gets the old text or the new
/// one, never half of it, and a crash, a full disk or a power cut in between
/// leaves the old one in place.
pub fn write_whole(path: &Path, text: &str) -> Result<()> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}-{}.tmp", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
    let new = path.with_file_name(name);
    let written = fs::File::create(&new).and_then(|mut f| {
        f.write_all(text.as_bytes())?;
        f.sync_all()
    });
    let moved = written.and_then(|()| replace(&new, path));
    if moved.is_err() {
        let _ = fs::remove_file(&new);
    }
    io_ctx(moved, "write", path)
}

/// Renames over an existing file.
pub(crate) fn replace(new: &Path, path: &Path) -> std::io::Result<()> {
    patiently(|| fs::rename(new, path))
}

/// Reads a file that [`write_whole`] writes. "Not found" means that there is
/// none, and not that it is being replaced just now.
pub fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    patiently(|| fs::read(path))
}

/// Virus scanners and backup programs hold a file for a moment; that is
/// waited out.
fn patiently<T>(work: impl Fn() -> std::io::Result<T>) -> std::io::Result<T> {
    let mut tries = 0;
    loop {
        let done = {
            let _turn = Turn::take();
            work()
        };
        match done {
            Err(e) if (e.kind() == ErrorKind::PermissionDenied || in_use(&e)) && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(25));
            }
            done => return done,
        }
    }
}

/// One at a time, among all programs of this app: on a busy PC, Windows says
/// "not found" for up to a third of a second while a file is replaced.
struct Turn(HANDLE);

impl Turn {
    /// None if it cannot be had. Then it goes without, as good as it can.
    fn take() -> Option<Turn> {
        let name: Vec<u16> = "Local\\BoiiiServerMaker-files\0".encode_utf16().collect();
        // SAFETY: the name ends with a zero and lives through the call.
        let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if mutex.is_null() {
            return None;
        }
        // SAFETY: a handle of our own. Abandoned: a program ended while it
        // had its turn, which is over with that.
        match unsafe { WaitForSingleObject(mutex, 1000) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Some(Turn(mutex)),
            _ => {
                // SAFETY: as above, and not used any more.
                unsafe { CloseHandle(mutex) };
                None
            }
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        // SAFETY: taken by this thread, and closed only here.
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

/// Reads a JSON file of this program. A missing one gives the defaults. So
/// does a damaged one, which is kept next to it as `<name>.corrupt`, because
/// the next save replaces it.
pub fn load_json<T: DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(bytes) = read(path) else {
        return T::default();
    };
    parse_json(&bytes).unwrap_or_else(|_| {
        keep_damaged(path, &bytes);
        T::default()
    })
}

/// Keeps what is in a damaged file next to it, once.
pub fn keep_damaged(path: &Path, bytes: &[u8]) {
    let mut kept = path.as_os_str().to_os_string();
    kept.push(".corrupt");
    if !fs::read(&kept).is_ok_and(|before| before == bytes) {
        let _ = fs::write(kept, bytes);
    }
}

pub fn parse_json<T: DeserializeOwned>(bytes: &[u8]) -> serde_json::Result<T> {
    // Some editors put an invisible mark in front of the text.
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    serde_json::from_slice(text)
}

/// True for junctions and symbolic links (the entry itself, not its target).
pub fn is_reparse_point(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
        .unwrap_or(false)
}

/// Where a junction or directory symlink points.
pub fn link_target(path: &Path) -> Option<PathBuf> {
    if let Ok(t) = junction::get_target(path) {
        return Some(t);
    }
    let t = fs::read_link(path).ok()?;
    let s = t.to_string_lossy();
    let s = s.strip_prefix(r"\??\").or_else(|| s.strip_prefix(r"\\?\")).unwrap_or(&s);
    let t = PathBuf::from(s);
    Some(if t.is_absolute() { t } else { path.parent()?.join(t) })
}

/// True for a junction or directory symlink whose target folder no longer
/// exists (the folder was moved or deleted). Real folders are never dangling.
pub fn is_dangling_link(path: &Path) -> bool {
    is_reparse_point(path) && link_target(path).is_some_and(|t| !t.is_dir())
}

/// Removes a dangling link (only the link: its target is gone anyway), so a
/// new one can be made. Returns false, and does nothing, for anything else.
pub fn remove_dangling_link(path: &Path) -> Result<bool> {
    if !is_dangling_link(path) {
        return Ok(false);
    }
    io_ctx(fs::remove_dir(path), "remove the broken link", path)?;
    Ok(true)
}

/// Creates a directory junction at `link` pointing to `target`.
pub fn make_junction(target: &Path, link: &Path) -> Result<()> {
    if let Some(parent) = link.parent() {
        io_ctx(fs::create_dir_all(parent), "create", parent)?;
    }
    junction::create(target, link)
        .map_err(|e| Error::Other(format!("create link {} -> {}: {e}", link.display(), target.display())))
}

#[derive(Debug, Default, Clone)]
pub struct CopyStats {
    pub files_copied: u64,
    pub files_skipped: u64,
    pub bytes_copied: u64,
    /// Files with a second name instead of a copy, see [`Way`].
    pub files_shared: u64,
    pub bytes_shared: u64,
    /// Files that were not there at all.
    pub files_added: u64,
    /// Good copies that became shared files.
    pub bytes_freed: u64,
    pub junctions_created: u64,
    /// Files that were present with the right size but different content
    /// (only counted when contents are verified).
    pub files_repaired: u64,
    pub warnings: Vec<String>,
}

/// True if both files have exactly the same content.
pub fn files_equal(a: &Path, b: &Path) -> std::io::Result<bool> {
    let mut fa = fs::File::open(a)?;
    let mut fb = fs::File::open(b)?;
    if fa.metadata()?.len() != fb.metadata()?.len() {
        return Ok(false);
    }
    let mut ba = vec![0u8; 1 << 20];
    let mut bb = vec![0u8; 1 << 20];
    loop {
        let n = read_full(&mut fa, &mut ba)?;
        let m = read_full(&mut fb, &mut bb)?;
        if n != m || ba[..n] != bb[..m] {
            return Ok(false);
        }
        if n == 0 {
            return Ok(true);
        }
    }
}

fn read_full(f: &mut fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        let n = f.read(&mut buf[filled..])?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    Ok(filled)
}

/// Asks Windows to write a just-copied file to the disk now. A copy
/// otherwise sits in memory for a while, and a power cut in that time leaves
/// a file of the right size filled with zeros.
pub(crate) fn flush_to_disk(path: &Path) {
    if let Ok(f) = fs::OpenOptions::new().write(true).open(path) {
        let _ = f.sync_all();
    }
}

/// True if a file that should hold data starts with nothing but zero bytes:
/// the mark of a copy that was cut off by a power loss.
pub fn looks_zeroed(path: &Path) -> bool {
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 64];
    match read_full(&mut f, &mut head) {
        Ok(n) if n > 0 => head[..n].iter().all(|b| *b == 0),
        _ => false,
    }
}

/// The last part of a text file, from the start of a line. All of it if it is
/// not larger than `most`.
pub fn read_end(path: &Path, most: u64) -> std::io::Result<String> {
    let mut f = fs::File::open(path)?;
    let start = f.metadata()?.len().saturating_sub(most);
    f.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    f.take(most).read_to_end(&mut bytes)?;
    let line = match start {
        0 => 0,
        _ => bytes.iter().position(|b| *b == b'\n').map_or(0, |end| end + 1),
    };
    Ok(String::from_utf8_lossy(&bytes[line..]).to_string())
}

/// Shortens a log to its `first` and its `last` part. Another program may go on
/// writing to it, if it opened the file for appending.
pub fn keep_ends(path: &Path, first: u64, last: u64) -> std::io::Result<()> {
    if fs::metadata(path)?.len() <= first.saturating_add(last) {
        return Ok(());
    }
    let mut begin = Vec::new();
    fs::File::open(path)?.take(first).read_to_end(&mut begin)?;
    let whole_lines = begin.iter().rposition(|b| *b == b'\n').map_or(0, |end| end + 1);
    let end = read_end(path, last)?;
    fs::File::options().write(true).open(path)?.set_len(whole_lines as u64)?;
    let mut f = fs::File::options().append(true).open(path)?;
    f.write_all(format!("(older lines were removed)\r\n{end}").as_bytes())
}

/// True if the last part of two files of the same size is the same. A copy
/// that was cut off can have the right size and end in zeros, because Windows
/// reserves the space first. This finds it without reading all of the file.
fn same_end(a: &Path, b: &Path) -> bool {
    const PART: u64 = 64 * 1024;
    let end = |path: &Path| -> std::io::Result<Vec<u8>> {
        let mut f = fs::File::open(path)?;
        let len = f.metadata()?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(PART)))?;
        let mut last = Vec::new();
        f.take(PART).read_to_end(&mut last)?;
        Ok(last)
    };
    matches!((end(a), end(b)), (Ok(a), Ok(b)) if a == b)
}

/// Copies one file. It gets its name only when all of it is there and on the
/// disk, so a copy that was cut off is never taken for a finished one.
/// `progress` is told how many bytes were copied since the last time.
pub fn copy_file(from: &Path, to: &Path, progress: &mut dyn FnMut(u64)) -> Result<()> {
    let part = part_of(to);
    let _ = fs::remove_file(&part);
    let copied = windows_copy(from, &part, progress).and_then(|()| {
        flush_to_disk(&part);
        replace(&part, to)
    });
    if copied.is_err() {
        let _ = fs::remove_file(&part);
    }
    io_ctx(copied, "copy to", to)
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

/// Windows' own copy, which also keeps the mark of files from the internet.
fn windows_copy(from: &Path, to: &Path, progress: &mut dyn FnMut(u64)) -> std::io::Result<()> {
    struct Told<'a> {
        progress: &'a mut dyn FnMut(u64),
        so_far: u64,
    }
    unsafe extern "system" fn step(
        _size: i64,
        copied: i64,
        _stream_size: i64,
        _stream_copied: i64,
        _stream: u32,
        _reason: u32,
        _from: HANDLE,
        _to: HANDLE,
        told: *const c_void,
    ) -> u32 {
        const PROGRESS_CONTINUE: u32 = 0;
        // SAFETY: `told` is the value below, which outlives the copy and is
        // used by nothing else meanwhile.
        let told = unsafe { &mut *(told as *mut Told) };
        let copied = copied.max(0) as u64;
        (told.progress)(copied.saturating_sub(told.so_far));
        told.so_far = copied;
        PROGRESS_CONTINUE
    }
    let mut told = Told { progress, so_far: 0 };
    let (from, to) = (wide(from), wide(to));
    // SAFETY: both names end in a zero and live until the call returns.
    let ok = unsafe {
        let told = std::ptr::addr_of_mut!(told) as *const c_void;
        CopyFileExW(from.as_ptr(), to.as_ptr(), Some(step), told, std::ptr::null_mut(), 0)
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Bytes this user can still write to the drive `path` is on, or will be on.
pub fn free_space(path: &Path) -> Option<u64> {
    let folder = wide(path.ancestors().find(|p| p.is_dir())?);
    let mut free = 0;
    // SAFETY: the name ends in a zero, and `free` lives until the call returns.
    let ok = unsafe {
        GetDiskFreeSpaceExW(folder.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut())
    };
    (ok != 0).then_some(free)
}

/// How files get from one folder into another.
#[derive(Clone, Copy)]
pub struct Way<'a> {
    /// Compare the content of the `fixed` files, too, and replace those that
    /// are not the same.
    pub repair: bool,
    /// The `fixed` files are not copied: they get a second name in the other
    /// folder. That takes no time and no room, but works on the same drive only.
    pub share: bool,
    /// Files whose content never changes, wherever they are.
    pub fixed: &'a dyn Fn(&Path) -> bool,
    /// Files and folders of the source that are not wanted.
    pub without: &'a dyn Fn(&Path) -> bool,
}

impl Way<'_> {
    /// Copies everything that is not there yet.
    pub const COPY: Way<'static> =
        Way { repair: false, share: false, fixed: &|_| false, without: &|_| false };
}

/// What [`put_file`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    /// It was there already.
    Nothing,
    Shared,
    Copied,
}

/// Which file it is, whatever its name: the drive, and the number there.
fn identity(path: &Path) -> Option<(u32, u32, u32)> {
    let file = fs::File::open(path).ok()?;
    // SAFETY: a plain structure of numbers, for which zeros are fine.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the file is open, and `info` lives until the call returns.
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
    (ok != 0).then_some((info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow))
}

/// Two names of one file, and not a file and its copy.
pub fn is_shared(a: &Path, b: &Path) -> bool {
    identity(a).is_some_and(|a| Some(a) == identity(b))
}

fn part_of(path: &Path) -> PathBuf {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    PathBuf::from(part)
}

/// Gives a file a second name. Whoever removes or replaces one of the two
/// leaves the other one as it is.
fn share_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if is_reparse_point(from) {
        return Err(ErrorKind::Unsupported.into());
    }
    let part = part_of(to);
    let _ = fs::remove_file(&part);
    let shared = fs::hard_link(from, &part).and_then(|()| replace(&part, to));
    if shared.is_err() {
        let _ = fs::remove_file(&part);
    }
    shared
}

/// Whether files can be shared with this folder, which may not exist yet: not
/// with another drive, and not on one with the format of a USB stick.
pub fn can_share(from: &Path, folder: &Path) -> bool {
    let Some(there) = folder.ancestors().find(|p| p.is_dir()) else { return false };
    let trial = there.join("bsm-share-test");
    let can = share_file(from, &trial).is_ok();
    let _ = fs::remove_file(&trial);
    can
}

/// Room that a file still needs: all of its size, or nothing.
pub fn bytes_missing(from: &Path, to: &Path, way: Way) -> u64 {
    let len = |p: &Path| fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| m.len());
    let fixed = (way.fixed)(from);
    match len(from) {
        Some(_) if fixed && way.share => 0,
        Some(size) if len(to) != Some(size) || fixed && way.repair && is_shared(from, to) => size,
        _ => 0,
    }
}

/// The same for everything [`copy_tree`] would copy.
pub fn tree_bytes_missing(src: &Path, dst: &Path, way: Way) -> u64 {
    let entries = fs::read_dir(src).into_iter().flatten().flatten();
    entries
        .map(|e| {
            let (from, to) = (e.path(), dst.join(e.file_name()));
            match e.file_type() {
                _ if (way.without)(&from) => 0,
                Ok(kind) if kind.is_dir() && !is_reparse_point(&from) => tree_bytes_missing(&from, &to, way),
                Ok(_) => bytes_missing(&from, &to, way),
                Err(_) => 0,
            }
        })
        .sum()
}

/// Bytes of the fixed files that are there as copies, and not shared.
pub fn tree_bytes_copied(src: &Path, dst: &Path, fixed: &dyn Fn(&Path) -> bool) -> u64 {
    let entries = fs::read_dir(src).into_iter().flatten().flatten();
    entries
        .map(|e| {
            let (from, to) = (e.path(), dst.join(e.file_name()));
            match e.file_type() {
                Ok(kind) if kind.is_dir() && !is_reparse_point(&from) => tree_bytes_copied(&from, &to, fixed),
                Ok(kind) if kind.is_file() && fixed(&from) => bytes_copied(&from, &to),
                _ => 0,
            }
        })
        .sum()
}

/// Size of a file that is a copy, or nothing.
pub fn bytes_copied(from: &Path, to: &Path) -> u64 {
    let len = |p: &Path| fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| m.len());
    len(to).filter(|size| len(from) == Some(*size) && !is_shared(from, to)).unwrap_or(0)
}

/// Copies `src` into `dst`.
///
/// * Linked folders (junctions, directory symlinks) are **not** followed. A
///   link to the same target is created instead, so linked workshop content
///   is not duplicated (on the reference PC that would have been ~65 GB).
/// * Files already present with the same size and the same end are skipped, so
///   an interrupted copy can simply be run again. Programs come last in every
///   folder: where the program is, the rest is there too.
/// * With `way.repair`, the content of the fixed files is compared as well, and
///   a file that differs is replaced.
/// * `progress` is called with each file about to be copied or compared, and
///   then with the bytes copied since the last call.
pub fn copy_tree(
    src: &Path,
    dst: &Path,
    way: Way,
    progress: &mut dyn FnMut(&Path, u64),
) -> Result<CopyStats> {
    let mut stats = CopyStats::default();
    copy_dir(src, dst, way, progress, &mut stats)?;
    Ok(stats)
}

fn copy_dir(
    src: &Path,
    dst: &Path,
    way: Way,
    progress: &mut dyn FnMut(&Path, u64),
    stats: &mut CopyStats,
) -> Result<()> {
    io_ctx(fs::create_dir_all(dst), "create", dst)?;
    let entries: std::io::Result<Vec<fs::DirEntry>> = io_ctx(fs::read_dir(src), "read", src)?.collect();
    let mut entries = io_ctx(entries, "read", src)?;
    entries.sort_by_key(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")));
    for entry in entries {
        let from = entry.path();
        if (way.without)(&from) {
            continue;
        }
        let to = dst.join(entry.file_name());
        let meta = io_ctx(fs::symlink_metadata(&from), "inspect", &from)?;
        let reparse = meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0;
        let is_dir = meta.file_attributes() & 0x10 != 0; // FILE_ATTRIBUTE_DIRECTORY

        if reparse && is_dir {
            if fs::symlink_metadata(&to).is_ok() {
                stats.files_skipped += 1;
                continue;
            }
            match link_target(&from) {
                Some(target) if target.is_dir() => match make_junction(&target, &to) {
                    Ok(()) => stats.junctions_created += 1,
                    Err(e) => stats.warnings.push(e.to_string()),
                },
                Some(target) => stats.warnings.push(format!(
                    "skipped link {} (target {} is missing)",
                    from.display(),
                    target.display()
                )),
                None => stats.warnings.push(format!("skipped link {} (unreadable target)", from.display())),
            }
        } else if is_dir {
            copy_dir(&from, &to, way, progress, stats)?;
        } else {
            // Regular file, or a file symlink (fs::copy copies its content).
            let len = fs::metadata(&from).map(|m| m.len()).unwrap_or(meta.len());
            let fixed = (way.fixed)(&from);
            let there = to.is_file();
            // Repair: other files (logs, player data) belong to the server by
            // now and are never overwritten, whatever their size.
            if there && way.repair && !fixed {
                stats.files_skipped += 1;
                continue;
            }
            if !there || way.repair {
                progress(&from, 0);
            }
            let right = is_copy(&from, &to, way.repair);
            let put = put_file(&from, &to, right, way, &mut |bytes| progress(&from, bytes))?;
            match put {
                Put::Nothing => stats.files_skipped += 1,
                Put::Shared => {
                    (stats.files_shared, stats.bytes_shared) =
                        (stats.files_shared + 1, stats.bytes_shared + len)
                }
                Put::Copied => {
                    (stats.files_copied, stats.bytes_copied) =
                        (stats.files_copied + 1, stats.bytes_copied + len)
                }
            }
            stats.files_repaired += u64::from(way.repair && there && !right);
            stats.files_added += u64::from(!there);
            stats.bytes_freed += if right && put == Put::Shared { len } else { 0 };
        }
    }
    Ok(())
}

/// Whether `to` has the content of `from`. `compare` reads all of it; without
/// it, the size and the end have to do.
pub fn is_copy(from: &Path, to: &Path, compare: bool) -> bool {
    let len = |p: &Path| fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| m.len());
    let same_size = len(from).is_some_and(|size| len(to) == Some(size));
    same_size
        && same_end(from, to)
        && (!compare || is_shared(from, to) || files_equal(from, to).unwrap_or(false))
}

/// Copies or shares one file. `right`: what is there has this content already,
/// see [`is_copy`]. Then only a repair changes something: a copy becomes a
/// shared file or the other way round, as `way` says.
pub fn put_file(from: &Path, to: &Path, right: bool, way: Way, progress: &mut dyn FnMut(u64)) -> Result<Put> {
    let share = way.share && (way.fixed)(from);
    if right && (!way.repair || is_shared(from, to) == share) {
        return Ok(Put::Nothing);
    }
    if let Some(parent) = to.parent() {
        io_ctx(fs::create_dir_all(parent), "create", parent)?;
    }
    if share && share_file(from, to).is_ok() {
        return Ok(Put::Shared);
    }
    // A good copy stays if it cannot be shared.
    if right && share {
        return Ok(Put::Nothing);
    }
    copy_file(from, to, progress)?;
    Ok(Put::Copied)
}

/// Extracts a zip archive into `dest`. Entries that would land outside
/// `dest` are refused. Returns the relative paths of the files written.
pub fn extract_zip<R: Read + Seek>(reader: R, dest: &Path) -> Result<Vec<PathBuf>> {
    let mut archive =
        zip::ZipArchive::new(reader).map_err(|e| Error::Other(format!("not a valid zip archive: {e}")))?;
    let mut written = Vec::new();
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| Error::Other(format!("zip entry {i}: {e}")))?;
        let Some(rel) = file.enclosed_name() else {
            let name = file.name().unwrap_or_default();
            return Err(Error::Other(format!("zip entry with unsafe path refused: {name}")));
        };
        let out = dest.join(&rel);
        if file.is_dir() {
            io_ctx(fs::create_dir_all(&out), "create", &out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            io_ctx(fs::create_dir_all(parent), "create", parent)?;
        }
        let mut target = io_ctx(fs::File::create(&out), "write", &out)?;
        io_ctx(std::io::copy(&mut file, &mut target), "write", &out)?;
        written.push(rel);
    }
    Ok(written)
}

pub fn extract_zip_file(zip_path: &Path, dest: &Path) -> Result<Vec<PathBuf>> {
    let f = io_ctx(fs::File::open(zip_path), "open", zip_path)?;
    extract_zip(f, dest)
}

pub fn size_text(bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.0;
    if mb < 1000.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{:.1} GB", mb / 1024.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_never_sees_half_a_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("list.json");
        let long = |n: u32| serde_json::to_string(&vec![n; 20_000]).unwrap();
        write_whole(&path, &long(0)).unwrap();
        std::thread::scope(|s| {
            let writer = s.spawn(|| (1..60).for_each(|n| write_whole(&path, &long(n)).unwrap()));
            while !writer.is_finished() {
                let seen: Vec<u32> = load_json(&path);
                assert_eq!(seen.len(), 20_000);
                assert!(seen.iter().all(|n| *n == seen[0]));
            }
        });
        assert_eq!(load_json::<Vec<u32>>(&path)[0], 59);
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1, "nothing is left behind");
    }

    #[test]
    fn a_file_that_is_held_for_a_moment_is_not_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("list.json");
        write_whole(&path, "[1, 2, 3]").unwrap();
        // What a virus scanner does: nobody else can open it.
        let held = open_alone(&path).unwrap();
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(120));
                drop(held);
            });
            assert_eq!(load_json::<Vec<u32>>(&path), [1, 2, 3]);
        });
        let start = std::time::Instant::now();
        assert!(load_json::<Vec<u32>>(&tmp.path().join("none.json")).is_empty());
        assert!(start.elapsed() < Duration::from_millis(400), "nobody waits for a file that is not there");
    }

    #[test]
    fn a_failed_write_keeps_the_old_file() {
        let tmp = tempfile::tempdir().unwrap();
        // A folder is in the way, so the new file cannot take its place.
        let path = tmp.path().join("settings.json");
        fs::create_dir_all(path.join("inside")).unwrap();
        let error = write_whole(&path, "{}").unwrap_err().to_string();
        assert!(error.starts_with(&format!("write {}:", path.display())), "{error}");
        assert!(path.join("inside").is_dir());
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    }

    #[test]
    fn damaged_json_is_kept_and_an_editor_mark_is_no_damage() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("list.json");
        assert_eq!(load_json::<Vec<u32>>(&path), Vec::<u32>::new());
        fs::write(&path, b"\xEF\xBB\xBF[1,2]").unwrap();
        assert_eq!(load_json::<Vec<u32>>(&path), vec![1, 2]);
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
        fs::write(&path, [0u8; 64]).unwrap(); // what a power cut can leave
        assert_eq!(load_json::<Vec<u32>>(&path), Vec::<u32>::new());
        assert_eq!(fs::read(tmp.path().join("list.json.corrupt")).unwrap(), [0u8; 64]);
    }

    #[test]
    fn copy_recreates_junctions_instead_of_following_them() {
        let tmp = tempfile::tempdir().unwrap();
        let workshop = tmp.path().join("workshop").join("123");
        fs::create_dir_all(&workshop).unwrap();
        fs::write(workshop.join("huge.ff"), vec![7u8; 4096]).unwrap();

        let src = tmp.path().join("src");
        fs::create_dir_all(src.join("zone")).unwrap();
        fs::write(src.join("server.exe"), b"exe").unwrap();
        fs::write(src.join("zone").join("a.ff"), b"aaaa").unwrap();
        make_junction(&workshop, &src.join("mods").join("123").join("zone")).unwrap();
        assert!(is_reparse_point(&src.join("mods").join("123").join("zone")));

        let dst = tmp.path().join("dst");
        let mut seen = Vec::new();
        let stats = copy_tree(&src, &dst, Way::COPY, &mut |p, _| seen.push(p.to_path_buf())).unwrap();

        assert_eq!(stats.files_copied, 2);
        assert_eq!(stats.bytes_copied, 7, "linked content must not be counted or copied");
        assert_eq!(stats.junctions_created, 1);
        assert!(stats.warnings.is_empty(), "{:?}", stats.warnings);
        let link = dst.join("mods").join("123").join("zone");
        assert!(is_reparse_point(&link), "destination must be a link, not a real folder");
        assert_eq!(crate::paths::norm(&link_target(&link).unwrap()), crate::paths::norm(&workshop));
        assert_eq!(fs::read(link.join("huge.ff")).unwrap().len(), 4096, "content reachable through the link");
        assert!(!seen.iter().any(|p| p.ends_with("huge.ff")));

        // Second run copies nothing.
        let again = copy_tree(&src, &dst, Way::COPY, &mut |_, _| {}).unwrap();
        assert_eq!((again.files_copied, again.junctions_created), (0, 0));
        assert_eq!(again.files_skipped, 3);
    }

    #[test]
    fn verify_finds_and_repairs_a_file_zeroed_by_a_power_loss() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        fs::create_dir_all(src.join("zone")).unwrap();
        let big: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8 + 1).collect();
        fs::write(src.join("zone").join("map.ff"), &big).unwrap();
        fs::write(src.join("zone").join("other.ff"), b"other").unwrap();
        fs::write(src.join("notes.log"), b"source log").unwrap();
        copy_tree(&src, &dst, Way::COPY, &mut |_, _| {}).unwrap();

        // Same size, content gone; and a log the server has rewritten since.
        fs::write(dst.join("zone").join("map.ff"), vec![0u8; big.len()]).unwrap();
        fs::write(dst.join("notes.log"), b"server log").unwrap();
        assert!(looks_zeroed(&dst.join("zone").join("map.ff")));
        assert!(!looks_zeroed(&src.join("zone").join("map.ff")));
        assert!(!looks_zeroed(&dst.join("missing")));
        assert!(!files_equal(&src.join("zone").join("map.ff"), &dst.join("zone").join("map.ff")).unwrap());

        // The normal run looks at sizes and ends. Damage in the middle is not seen.
        let mut middle = big.clone();
        middle[1_000_000] ^= 0xFF;
        fs::write(dst.join("zone").join("map.ff"), &middle).unwrap();
        fs::write(dst.join("notes.log"), b"source log").unwrap();
        let plain = copy_tree(&src, &dst, Way::COPY, &mut |_, _| {}).unwrap();
        assert_eq!((plain.files_copied, plain.files_repaired), (0, 0));
        fs::write(dst.join("notes.log"), b"server log").unwrap();

        // Repair compares the game files and leaves the log alone.
        let only_ff = |p: &Path| p.extension().map(|e| e == "ff").unwrap_or(false);
        let repair = Way { repair: true, fixed: &only_ff, ..Way::COPY };
        let fixed = copy_tree(&src, &dst, repair, &mut |_, _| {}).unwrap();
        assert_eq!((fixed.files_copied, fixed.files_repaired, fixed.files_skipped), (1, 1, 2));
        assert_eq!(fs::read(dst.join("zone").join("map.ff")).unwrap(), big);
        assert_eq!(fs::read(dst.join("notes.log")).unwrap(), b"server log");

        // A difference in the last byte of a large file is found too.
        let mut tail = big.clone();
        *tail.last_mut().unwrap() ^= 0xFF;
        fs::write(dst.join("zone").join("map.ff"), &tail).unwrap();
        let (from, to) = (src.join("zone").join("map.ff"), dst.join("zone").join("map.ff"));
        let again = || put_file(&from, &to, is_copy(&from, &to, true), repair, &mut |_| {}).unwrap();
        assert_eq!((again(), again()), (Put::Copied, Put::Nothing));
        assert!(files_equal(&src.join("zone").join("map.ff"), &dst.join("zone").join("map.ff")).unwrap());
    }

    #[test]
    fn a_copy_that_was_cut_off_is_noticed_and_made_again() {
        let tmp = tempfile::tempdir().unwrap();
        let (src, dst) = (tmp.path().join("src"), tmp.path().join("dst"));
        fs::create_dir_all(src.join("zone")).unwrap();
        fs::create_dir_all(dst.join("zone")).unwrap();
        let big: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8 + 1).collect();
        fs::write(src.join("a server.EXE"), b"MZ").unwrap();
        fs::write(src.join("zone").join("map.ff"), &big).unwrap();
        // What Windows leaves: the full size, the start of the content, zeros.
        let mut cut = big.clone();
        cut[1_000_000..].fill(0);
        fs::write(dst.join("zone").join("map.ff"), &cut).unwrap();
        fs::write(dst.join("zone").join("map.ff.part"), b"left behind").unwrap();
        assert!(!same_end(&src.join("zone").join("map.ff"), &dst.join("zone").join("map.ff")));

        let (mut order, mut bytes) = (Vec::new(), 0);
        let stats = copy_tree(&src, &dst, Way::COPY, &mut |p, n| {
            if n == 0 && order.last().map(PathBuf::as_path) != Some(p) {
                order.push(p.to_path_buf());
            }
            bytes += n;
        })
        .unwrap();
        assert_eq!((stats.files_copied, bytes), (2, big.len() as u64 + 2));
        assert!(order.last().unwrap().ends_with("a server.EXE"), "the program shows that all is there");
        assert_eq!(fs::read(dst.join("zone").join("map.ff")).unwrap(), big);
        assert_eq!(fs::read_dir(dst.join("zone")).unwrap().count(), 1, "nothing is left behind");
    }

    #[test]
    fn shared_files_take_no_room_and_go_their_own_ways() {
        let tmp = tempfile::tempdir().unwrap();
        let (src, dst) = (tmp.path().join("game"), tmp.path().join("server"));
        fs::create_dir_all(src.join("zone")).unwrap();
        let (from, to) = (src.join("zone").join("map.ff"), dst.join("zone").join("map.ff"));
        fs::write(&from, [7; 5000]).unwrap();
        fs::write(src.join("players.log"), [1; 30]).unwrap();
        let only_ff = |p: &Path| p.extension().is_some_and(|e| e == "ff");
        let way = Way { share: true, fixed: &only_ff, ..Way::COPY };
        assert!(can_share(&from, &dst.join("not there yet")));
        assert!(!can_share(&src.join("missing.ff"), &dst));
        assert_eq!(tree_bytes_missing(&src, &dst, way), 30, "the log is the server's own");
        let stats = copy_tree(&src, &dst, way, &mut |_, _| {}).unwrap();
        assert_eq!((stats.files_shared, stats.bytes_shared, stats.files_copied), (1, 5000, 1));
        assert!(is_shared(&from, &to) && !is_shared(&src.join("players.log"), &dst.join("players.log")));
        assert_eq!(copy_tree(&src, &dst, way, &mut |_, _| {}).unwrap().files_skipped, 2);

        // Steam brings a new version: a new file with the old name.
        fs::write(src.join("new"), [8; 6000]).unwrap();
        fs::rename(src.join("new"), &from).unwrap();
        assert_eq!(fs::read(&to).unwrap(), [7; 5000], "the server keeps its own until the next setup");
        assert_eq!(copy_tree(&src, &dst, way, &mut |_, _| {}).unwrap().files_shared, 1);
        assert_eq!(fs::read(&to).unwrap(), [8; 6000]);

        // Only a repair turns shared files into copies, and copies into shared files.
        let copies = Way { share: false, ..way };
        assert_eq!(copy_tree(&src, &dst, copies, &mut |_, _| {}).unwrap().files_skipped, 2);
        let repair = Way { repair: true, ..copies };
        assert_eq!(bytes_missing(&from, &to, repair), 6000);
        let stats = copy_tree(&src, &dst, repair, &mut |_, _| {}).unwrap();
        assert_eq!((stats.files_copied, stats.files_repaired), (1, 0));
        assert!(!is_shared(&from, &to));
        let stats = copy_tree(&src, &dst, Way { share: true, ..repair }, &mut |_, _| {}).unwrap();
        assert_eq!((stats.files_shared, stats.files_repaired, stats.bytes_freed), (1, 0, 6000));
        assert!(is_shared(&from, &to));

        // The server folder can go: the game stays whole.
        fs::remove_dir_all(&dst).unwrap();
        assert_eq!(fs::read(&from).unwrap(), [8; 6000]);
        assert_eq!(fs::read_dir(src.join("zone")).unwrap().count(), 1, "nothing is left behind");
    }

    #[test]
    fn a_log_is_shortened_while_it_is_written() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("server.log");
        let mut writer = fs::File::options().create(true).append(true).open(&path).unwrap();
        for n in 0..1000 {
            writeln!(writer, "line {n}").unwrap();
        }
        assert_eq!(read_end(&path, 1_000_000).unwrap().lines().count(), 1000);
        assert_eq!(read_end(&path, 20).unwrap(), "line 998\nline 999\n", "no half lines");
        keep_ends(&path, 10, 1_000_000).unwrap();
        assert_eq!(read_end(&path, 1_000_000).unwrap().lines().count(), 1000, "it is short enough");
        keep_ends(&path, 20, 100).unwrap();
        writeln!(writer, "after").unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("line 0\nline 1\n(older lines were removed)\r\nline 989\n"), "{text}");
        assert!(text.ends_with("line 999\nafter\n"), "{text}");
        keep_ends(&path, 0, 20).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "(older lines were removed)\r\nline 999\nafter\n");
    }

    #[test]
    fn a_failed_copy_leaves_the_old_file() {
        let tmp = tempfile::tempdir().unwrap();
        let old = tmp.path().join("old");
        fs::write(&old, b"old").unwrap();
        assert!(copy_file(&tmp.path().join("missing"), &old, &mut |_| {}).is_err());
        assert_eq!(fs::read(&old).unwrap(), b"old");
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    }

    #[test]
    fn counts_what_is_still_to_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let (src, dst) = (tmp.path().join("src"), tmp.path().join("dst"));
        let elsewhere = tmp.path().join("elsewhere");
        for dir in [&src.join("zone"), &dst, &elsewhere] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(elsewhere.join("huge.ff"), [1; 5000]).unwrap();
        make_junction(&elsewhere, &src.join("linked")).unwrap();
        fs::write(src.join("a"), [1; 100]).unwrap();
        fs::write(src.join("zone").join("b"), [1; 20]).unwrap();
        assert_eq!(tree_bytes_missing(&src, &dst, Way::COPY), 120, "linked folders are not copied");
        fs::write(dst.join("a"), [1; 100]).unwrap();
        assert_eq!(tree_bytes_missing(&src, &dst, Way::COPY), 20);

        let not_there_yet = dst.join("some").join("new folder");
        assert!(free_space(&not_there_yet).unwrap() > 0);
    }

    #[test]
    fn dangling_junction_is_a_warning_not_a_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("target");
        fs::create_dir_all(&target).unwrap();
        let src = tmp.path().join("src");
        make_junction(&target, &src.join("link")).unwrap();
        fs::remove_dir(&target).unwrap();
        let stats = copy_tree(&src, &tmp.path().join("dst"), Way::COPY, &mut |_, _| {}).unwrap();
        assert_eq!(stats.warnings.len(), 1);
        assert!(!tmp.path().join("dst").join("link").exists());

        // Only the dangling link itself is removed; real folders and working links stay.
        let real = tmp.path().join("real");
        fs::create_dir_all(&real).unwrap();
        make_junction(&real, &src.join("working")).unwrap();
        assert!(!remove_dangling_link(&real).unwrap());
        assert!(!remove_dangling_link(&src.join("working")).unwrap());
        assert!(!remove_dangling_link(&src.join("missing")).unwrap());
        assert!(remove_dangling_link(&src.join("link")).unwrap());
        assert!(fs::symlink_metadata(src.join("link")).is_err());
        assert!(real.is_dir() && src.join("working").is_dir());
    }

    #[test]
    fn zip_roundtrip_and_path_traversal_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let opt = zip::write::SimpleFileOptions::default();
            w.start_file("a/b.txt", opt).unwrap();
            w.write_all(b"hello").unwrap();
            w.finish().unwrap();
        }
        buf.set_position(0);
        let files = extract_zip(buf, tmp.path()).unwrap();
        assert_eq!(files, vec![PathBuf::from("a/b.txt")]);
        assert_eq!(fs::read(tmp.path().join("a").join("b.txt")).unwrap(), b"hello");

        let mut evil = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut evil);
            w.start_file("../outside.txt", zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(b"x").unwrap();
            w.finish().unwrap();
        }
        evil.set_position(0);
        assert!(extract_zip(evil, &tmp.path().join("in")).is_err());
        assert!(!tmp.path().join("outside.txt").exists());
    }
}
