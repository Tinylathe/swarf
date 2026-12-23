//! Moves things to the Recycle Bin, and refuses anything that would delete them for good.

use crate::guard::{Guard, in_the_bin};
use crate::scan::{Scan, day, prepare};
use crate::tree::ROOT;
use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;
use windows::Win32::Foundation::{E_ABORT, HWND};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::core::{HRESULT, HSTRING, PCWSTR, Ref, Result, implement};

/// Set by Windows when it means to use the bin. It is missing on drives without a bin, but Windows
/// also sets it for a file that is too big for the bin and then deletes that file for good.
/// That is why the size is checked first, see `bin_size`.
const TO_THE_BIN: u32 = 0x80;

pub struct Wish {
    pub path: PathBuf,
    /// For a duplicate: the copy that stays. Both are compared again first.
    pub kept: Option<PathBuf>,
    pub seen: Seen,
}

/// What the person saw when they agreed.
pub enum Seen {
    /// The length, the day of the last change, and when the scan began.
    File { len: u64, day: u16, scanned: SystemTime },
    /// The number of files at any depth.
    Folder { files: u32 },
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Outcome {
    Moved,
    Refused(String),
    /// Windows deleted it without the bin, against what Swarf asked.
    Lost,
}

#[implement(IFileOperationProgressSink)]
struct OnlyRecycle {
    lost: Arc<AtomicBool>,
}

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for OnlyRecycle_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Result<()> {
        if flags & TO_THE_BIN == 0 { Err(E_ABORT.into()) } else { Ok(()) }
    }
    fn PostDeleteItem(&self, _: u32, _: Ref<IShellItem>, result: HRESULT, in_bin: Ref<IShellItem>) -> Result<()> {
        if result.is_ok() && in_bin.is_none() {
            self.lost.store(true, Relaxed);
        }
        Ok(())
    }
    fn StartOperations(&self) -> Result<()> { Ok(()) }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> { Ok(()) }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn PostMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> { Ok(()) }
    fn ResetTimer(&self) -> Result<()> { Ok(()) }
    fn PauseTimer(&self) -> Result<()> { Ok(()) }
    fn ResumeTimer(&self) -> Result<()> { Ok(()) }
}

/// Moves each wish to the Recycle Bin. Call it on a thread of its own: it may take long.
pub fn recycle(wishes: &[Wish], guard: &Guard, owner: Option<HWND>) -> Vec<Outcome> {
    // Safe: started and ended on the same thread.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    let out = wishes.iter().map(|w| one(w, guard, owner)).collect();
    if com.is_ok() {
        unsafe { CoUninitialize() };
    }
    out
}

fn one(wish: &Wish, guard: &Guard, owner: Option<HWND>) -> Outcome {
    let no = |why: &str| Outcome::Refused(why.into());
    const CHANGED: &str = "It changed since the scan. Scan again first.";
    if let Some(why) = guard.refuses(&wish.path) {
        return no(why);
    }
    let Ok(now) = std::fs::symlink_metadata(&wish.path) else { return no("It is not there any more.") };
    let size = match wish.seen {
        Seen::File { len, day: then, scanned } => {
            let day = day(now.last_write_time() as i64 / 10_000_000 - 11_644_473_600);
            // A date in the future says nothing about the scan, so only the day counts for those.
            let later = now.modified().is_ok_and(|m| m > scanned && m <= SystemTime::now());
            if !now.is_file() || now.len() != len || day != then || later {
                return no(CHANGED);
            }
            len
        }
        Seen::Folder { files } => {
            if !now.is_dir() {
                return no(CHANGED);
            }
            let Some((count, size)) = measure(&wish.path) else {
                return no("Windows keeps a part of it closed, so Swarf can’t tell what is in it.");
            };
            if count != files {
                return no(&format!("It holds {} now, not {}. Scan again first.", crate::fmt::plural(count.into(), "file", "files"), crate::fmt::count(files.into())));
            }
            size
        }
    };
    if let Some(kept) = &wish.kept {
        if in_the_bin(kept) {
            return no("The other copy is already in the Recycle Bin, so this one stays.");
        }
        if !crate::dupes::still_equal(&wish.path, kept) {
            return no("The two copies are no longer the same, so both stay.");
        }
    }
    let bin = bin_size(&wish.path);
    if bin == 0 {
        return no("The Recycle Bin of this drive is turned off, so this would be final. It stays.");
    }
    if size > bin {
        return no("Too big for the bin of this drive: Windows would delete it for good. It stays.");
    }
    let lost = Arc::new(AtomicBool::new(false));
    match shell_delete(&wish.path, owner, &lost) {
        _ if !exists(&wish.path) => if lost.load(Relaxed) { Outcome::Lost } else { Outcome::Moved },
        Err(e) if e.code() == E_ABORT => no("There is no Recycle Bin here, or this is too big for it. It stays."),
        Err(e) => no(&format!("Windows said no: {}", e.message())),
        Ok(true) => no("There is no bin here (a USB stick or a network drive), or this is too big. It stays."),
        Ok(false) => no("Windows left it there. A program may be using it."),
    }
}

/// Counts a folder again, the same way as the scan did.
fn measure(folder: &Path) -> Option<(u32, u64)> {
    let (root, _) = prepare(folder).ok()?;
    let scan = Scan::start(root, false);
    scan.wait();
    let tree = scan.tree.read().unwrap();
    let mut size = 0;
    tree.each_file(ROOT, |id, _| size += tree.length(id));
    (!scan.is_partial() && tree.denied == 0).then_some((tree.node(ROOT).files, size))
}

fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// How large one item may be to fit in the bin of its drive, in bytes.
///
/// A drive that Windows can't name (a network share) gets no limit here: `PreDeleteItem` stops those.
/// Windows remembers the size for as long as a program runs, so this keeps the smallest one it saw.
fn bin_size(path: &Path) -> u64 {
    static SMALLEST: LazyLock<Mutex<HashMap<String, u64>>> = LazyLock::new(Default::default);
    let Some((root, volume)) = volume_of(path) else { return u64::MAX };
    const POLICY: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
    let mut total = 0;
    unsafe { _ = GetDiskFreeSpaceExW(&HSTRING::from(root.as_str()), None, Some(&mut total), None) };
    // Without a setting, Windows takes a little more than a twentieth of the drive.
    let own = format!(r"{BIN}\{volume}");
    let set = number(HKEY_CURRENT_USER, &own, "MaxCapacity");
    let mut size = set.map_or(total / 20, |mb| u64::from(mb) << 20);
    for hive in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        if let Some(percent) = number(hive, POLICY, "RecycleBinSize") {
            size = size.min(total / 100 * u64::from(percent));
        }
    }
    // "Don't move files to the Recycle Bin. Remove files immediately when deleted."
    if number(HKEY_CURRENT_USER, &own, "NukeOnDelete") == Some(1) {
        size = 0;
    }
    let mut smallest = SMALLEST.lock().unwrap();
    let known = smallest.entry(volume).or_insert(size);
    *known = size.min(*known);
    *known
}

const BIN: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume";

/// The root of the drive and its number, such as `C:\` and `{1b2c…}`.
fn volume_of(path: &Path) -> Option<(String, String)> {
    let (mut root, mut name) = ([0u16; 512], [0u16; 64]);
    unsafe {
        GetVolumePathNameW(&HSTRING::from(path.as_os_str()), &mut root).ok()?;
        GetVolumeNameForVolumeMountPointW(PCWSTR(root.as_ptr()), &mut name).ok()?;
    }
    let text = |t: &[u16]| String::from_utf16_lossy(t).trim_end_matches('\0').to_string();
    let name = text(&name);
    let volume = &name[name.find('{')?..=name.find('}')?];
    Some((text(&root), volume.to_string()))
}

fn number(hive: HKEY, key: &str, name: &str) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4u32);
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let read = unsafe { RegGetValueW(hive, &key, &name, RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size)) };
    read.is_ok().then_some(value)
}

/// `Ok(true)` when something stopped the operation.
fn shell_delete(path: &Path, owner: Option<HWND>, lost: &Arc<AtomicBool>) -> Result<bool> {
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOperationFlags(FILEOPERATION_FLAGS(
            FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_NOERRORUI.0 | FOFX_RECYCLEONDELETE.0 | FOFX_EARLYFAILURE.0,
        ))?;
        if let Some(owner) = owner {
            op.SetOwnerWindow(owner)?;
        }
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
        let sink: IFileOperationProgressSink = OnlyRecycle { lost: lost.clone() }.into();
        op.DeleteItem(&item, &sink)?;
        op.PerformOperations()?;
        Ok(op.GetAnyOperationsAborted()?.as_bool())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn set(volume: &str, megabytes: Option<u32>) {
        let (key, name) = (HSTRING::from(format!(r"{BIN}\{volume}")), HSTRING::from("MaxCapacity"));
        unsafe {
            _ = match megabytes {
                Some(mb) => RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, REG_DWORD.0, Some((&raw const mb).cast()), 4),
                None => RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name),
            };
        }
    }

    /// Shows what Windows does with a file that is too big for the bin, and that Swarf never lets it.
    #[test]
    #[ignore = "makes the Recycle Bin tiny for a moment, so only the build server runs it"]
    fn too_big_for_the_bin() {
        let dir = std::env::temp_dir().join(format!("swarf-big-{}", std::process::id()));
        fs::create_dir_all(dir.join("folder")).unwrap();
        let (a, b, c) = (dir.join("a.iso"), dir.join("b.iso"), dir.join("folder/c.iso"));
        for f in [&a, &b, &c] {
            fs::write(f, vec![7; 4 << 20]).unwrap();
        }
        let (_, volume) = volume_of(&a).unwrap();
        let old = number(HKEY_CURRENT_USER, &format!(r"{BIN}\{volume}"), "MaxCapacity");
        println!("the bin here: {old:?} MB, counted as {} bytes", bin_size(&a));
        set(&volume, Some(1));

        let guard = Guard::default();
        let seen = Seen::File { len: 4 << 20, day: (SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs() / 86_400) as u16, scanned: SystemTime::now() };
        let file = recycle(&[Wish { path: b.clone(), kept: None, seen }], &guard, None).remove(0);
        let folder = recycle(&[Wish { path: dir.join("folder"), kept: None, seen: Seen::Folder { files: 1 } }], &guard, None).remove(0);

        // The same file without the check, to see that the check is needed.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let lost = Arc::new(AtomicBool::new(false));
        let raw = shell_delete(&a, None, &lost);
        println!("without the check: {raw:?}, still there: {}, noticed as lost: {}", a.exists(), lost.load(Relaxed));
        if com.is_ok() {
            unsafe { CoUninitialize() };
        }
        set(&volume, old);

        println!("with the check: {file:?}, {folder:?}");
        assert!(matches!(file, Outcome::Refused(_)) && b.exists());
        assert!(matches!(folder, Outcome::Refused(_)) && c.exists());
        assert!(a.exists() || lost.load(Relaxed), "a file that is gone for good must be noticed");
        fs::remove_dir_all(&dir).unwrap();
    }
}
