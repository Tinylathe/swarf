//! Reads folders with several threads and fills the tree while the window already shows it.

use crate::tree::{CLOUD, DIR, Entry, Id, ROOT, SHORTCUT, SYSTEM, Tree};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Instant, SystemTime};

pub struct Scan {
    pub tree: Arc<RwLock<Tree>>,
    pub started: SystemTime,
    shared: Arc<Shared>,
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
    stop: AtomicBool,
    done: AtomicBool,
    full: AtomicBool,
    millis: AtomicU64,
    links: bool,
}

struct Queue {
    folders: Vec<(Id, PathBuf)>,
    busy: usize,
}

impl Scan {
    /// Starts reading `root`. `links` says whether file numbers can be trusted to find hard links.
    pub fn start(root: PathBuf, links: bool) -> Scan {
        // Most of the time goes to waiting for the disk, so there are more threads than cores.
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        Scan::with_threads(root, links, (cores * 2).clamp(4, 16))
    }

    pub fn with_threads(root: PathBuf, links: bool, threads: usize) -> Scan {
        let tree = Arc::new(RwLock::new(Tree::new(root.clone())));
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue { folders: vec![(ROOT, root)], busy: 0 }),
            wake: Condvar::new(),
            stop: AtomicBool::new(false),
            done: AtomicBool::new(false),
            full: AtomicBool::new(false),
            millis: AtomicU64::new(0),
            links,
        });
        let (started, clock) = (SystemTime::now(), Instant::now());
        for _ in 0..threads {
            let (tree, shared) = (tree.clone(), shared.clone());
            std::thread::spawn(move || shared.work(&tree, clock));
        }
        Scan { tree, started, shared }
    }

    pub fn stop(&self) {
        self.shared.stop.store(true, Relaxed);
        self.shared.wake.notify_all();
    }

    pub fn is_done(&self) -> bool {
        self.shared.done.load(Relaxed)
    }

    /// True when it was stopped early, by the person or because the tree is full.
    pub fn is_partial(&self) -> bool {
        self.shared.stop.load(Relaxed)
    }

    pub fn is_full(&self) -> bool {
        self.shared.full.load(Relaxed)
    }

    pub fn millis(&self) -> u64 {
        self.shared.millis.load(Relaxed)
    }

    pub fn wait(&self) {
        while !self.is_done() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Shared {
    fn work(&self, tree: &RwLock<Tree>, started: Instant) {
        let mut buffer = Vec::new();
        loop {
            let (id, path) = {
                let mut q = self.queue.lock().unwrap();
                loop {
                    if self.stop.load(Relaxed) {
                        q.folders.clear();
                    }
                    if let Some(next) = q.folders.pop() {
                        q.busy += 1;
                        break next;
                    }
                    if q.busy == 0 {
                        // The last thread out closes the scan.
                        if !self.done.load(Relaxed) {
                            tree.write().unwrap().finish();
                            self.millis.store(started.elapsed().as_millis() as u64, Relaxed);
                            self.done.store(true, Relaxed);
                        }
                        self.wake.notify_all();
                        return;
                    }
                    q = self.wake.wait(q).unwrap();
                }
            };
            let found = read_folder(&path, self.links, &mut buffer);
            let inside = {
                let mut tree = tree.write().unwrap();
                match found {
                    Ok(entries) => tree.add(id, entries).unwrap_or_else(|| {
                        self.full.store(true, Relaxed);
                        self.stop.store(true, Relaxed);
                        Vec::new()
                    }),
                    Err(_) => {
                        tree.deny(id);
                        Vec::new()
                    }
                }
            };
            let mut q = self.queue.lock().unwrap();
            q.busy -= 1;
            let more = inside.len();
            q.folders.extend(inside.into_iter().map(|(id, name)| (id, path.join(name))));
            drop(q);
            if more == 1 { self.wake.notify_one() } else { self.wake.notify_all() }
        }
    }
}

/// The folder Swarf was started with. Windows hands `"D:\"` over as `D:"`, because `\"` stands for a quote mark.
/// No path holds a quote mark, so the path ends there. And `D:` alone would mean the folder last used on that
/// drive, when the person means the drive.
pub fn from_argument(given: &OsStr) -> PathBuf {
    let Some(text) = given.to_str() else { return given.into() };
    let text = text.split('"').next().unwrap_or(text);
    if text.len() == 2 && text.ends_with(':') { format!("{text}\\").into() } else { text.into() }
}

/// Days since 1970, kept inside 16 bits (until the year 2149).
pub(crate) fn day(seconds: i64) -> u16 {
    seconds.div_euclid(86_400).clamp(0, i64::from(u16::MAX)) as u16
}

#[cfg(windows)]
mod os {
    use super::*;
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows::Win32::Foundation::{CloseHandle, ERROR_NO_MORE_FILES};
    use windows::Win32::Storage::FileSystem::*;
    use windows::core::{Error, PCWSTR, Result};

    const BUFFER: usize = 128 * 1024;
    /// Windows sets this bit on tags that stand for another place: junctions and symbolic links.
    const NAME_SURROGATE: u32 = 0x2000_0000;

    /// The `\\?\` form, which also works for paths longer than 260 letters.
    pub fn wide(path: &Path) -> Vec<u16> {
        let raw: Vec<u16> = path.as_os_str().encode_wide().collect();
        let text = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        let mut out = if raw.starts_with(&text(r"\\?\")) {
            Vec::new()
        } else if raw.starts_with(&text(r"\\")) {
            text(r"\\?\UNC")
        } else {
            text(r"\\?\")
        };
        let skip = usize::from(out.len() > 4);
        out.extend(raw[skip..].iter().map(|&c| if c == u16::from(b'/') { u16::from(b'\\') } else { c }));
        out.push(0);
        out
    }

    pub fn read_folder(path: &Path, links: bool, buffer: &mut Vec<u64>) -> Result<Vec<Entry>> {
        buffer.resize(BUFFER / 8, 0);
        let name = wide(path);
        // Safe: `name` ends with 0 and lives until the call returns.
        let handle = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            )?
        };
        let mut out = Vec::new();
        let result = loop {
            // Safe: the buffer is 8-byte aligned and exactly BUFFER bytes long.
            let more = unsafe {
                GetFileInformationByHandleEx(handle, FileIdBothDirectoryInfo, buffer.as_mut_ptr().cast(), BUFFER as u32)
            };
            match more {
                Ok(()) => unsafe { read_entries(buffer.as_ptr().cast(), links, &mut out) },
                Err(e) if e.code() == ERROR_NO_MORE_FILES.to_hresult() => break Ok(out),
                // Some disks and servers end a listing with another code. Keep what was read.
                Err(e) => break if out.is_empty() { Err::<_, Error>(e) } else { Ok(out) },
            }
        };
        unsafe { _ = CloseHandle(handle) };
        result
    }

    /// Safety: `at` points to a buffer that Windows filled with FILE_ID_BOTH_DIR_INFO records.
    unsafe fn read_entries(mut at: *const u8, links: bool, out: &mut Vec<Entry>) {
        loop {
            let info = at.cast::<FILE_ID_BOTH_DIR_INFO>();
            let (next, entry) = unsafe {
                let i = &*info;
                let name = std::slice::from_raw_parts((&raw const (*info).FileName).cast::<u16>(), i.FileNameLength as usize / 2);
                let dots = name == [46] || name == [46, 46];
                (i.NextEntryOffset, (!dots).then(|| entry(i, OsString::from_wide(name), links)))
            };
            out.extend(entry);
            if next == 0 {
                return;
            }
            at = unsafe { at.add(next as usize) };
        }
    }

    fn entry(i: &FILE_ID_BOTH_DIR_INFO, name: OsString, links: bool) -> Entry {
        let has = |bit: FILE_FLAGS_AND_ATTRIBUTES| i.FileAttributes & bit.0 != 0;
        let is_dir = has(FILE_ATTRIBUTE_DIRECTORY);
        let mut flags = if is_dir { DIR } else { 0 };
        // For a reparse point, EaSize holds its tag. Cloud and compressed files have one too, and count as files.
        if has(FILE_ATTRIBUTE_REPARSE_POINT) && i.EaSize & NAME_SURROGATE != 0 {
            flags |= SHORTCUT;
        }
        if has(FILE_ATTRIBUTE_OFFLINE) || has(FILE_ATTRIBUTE_RECALL_ON_OPEN) || has(FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS) {
            flags |= CLOUD;
        }
        if has(FILE_ATTRIBUTE_SYSTEM) {
            flags |= SYSTEM;
        }
        let real = flags & (DIR | SHORTCUT) == 0;
        Entry {
            name,
            size: if real { i.AllocationSize.max(0) as u64 } else { 0 },
            len: if real { i.EndOfFile.max(0) as u64 } else { 0 },
            day: day(i.LastWriteTime / 10_000_000 - 11_644_473_600),
            flags,
            file_id: if links && real { i.FileId as u64 } else { 0 },
        }
    }

    /// The real path (no short names, no links) and whether hard links can be recognised there.
    pub fn prepare(path: &Path) -> std::io::Result<(PathBuf, bool)> {
        let real = std::fs::canonicalize(path)?;
        if !real.is_dir() {
            return Err(std::io::ErrorKind::NotADirectory.into());
        }
        let text = real.to_string_lossy();
        let plain = match text.strip_prefix(r"\\?\UNC\") {
            Some(rest) => PathBuf::from(format!(r"\\{rest}")),
            None => PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text)),
        };
        // A name that is not valid Unicode would not survive the text step: keep the original then.
        let plain = if plain.exists() { plain } else { real.clone() };
        let ntfs = plain.ancestors().last().is_some_and(|root| {
            let (root, mut fs) = (wide(root), [0u16; 32]);
            let ok = unsafe { GetVolumeInformationW(PCWSTR(root.as_ptr()), None, None, None, None, Some(&mut fs)) }.is_ok();
            ok && String::from_utf16_lossy(&fs).trim_end_matches('\0') == "NTFS"
        });
        Ok((plain, ntfs))
    }
}

#[cfg(not(windows))]
mod os {
    //! Only for running the tests and trying things out on other systems.
    use super::*;
    use std::os::unix::fs::MetadataExt;

    pub fn read_folder(path: &Path, links: bool, _: &mut Vec<u64>) -> std::io::Result<Vec<Entry>> {
        let mut out = Vec::new();
        for item in std::fs::read_dir(path)?.flatten() {
            let Ok(m) = item.metadata() else { continue };
            let (is_dir, link) = (m.is_dir(), m.is_symlink());
            let real = !is_dir && !link;
            out.push(Entry {
                name: item.file_name(),
                size: if real { m.blocks() * 512 } else { 0 },
                len: if real { m.len() } else { 0 },
                day: day(m.mtime()),
                flags: if is_dir { DIR } else if link { SHORTCUT } else { 0 },
                file_id: if links && real && m.nlink() > 1 { m.ino() } else { 0 },
            });
        }
        _ = (CLOUD, SYSTEM);
        Ok(out)
    }

    pub fn prepare(path: &Path) -> std::io::Result<(PathBuf, bool)> {
        let real = std::fs::canonicalize(path)?;
        if real.is_dir() { Ok((real, true)) } else { Err(std::io::ErrorKind::NotADirectory.into()) }
    }
}

pub use os::prepare;
use os::read_folder;
#[cfg(windows)]
pub use os::wide;
