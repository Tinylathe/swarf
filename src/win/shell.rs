//! Small questions and requests to Windows.

use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};
use swarf::guard::{APP, Guard, SYSTEM_FILE};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{GUID, HSTRING, PCWSTR, w};

pub struct Drive {
    pub root: PathBuf,
    pub name: String,
    pub total: u64,
    pub free: u64,
}

pub fn space(root: &Path) -> Option<(u64, u64)> {
    let (mut total, mut free) = (0, 0);
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(root.as_os_str()), None, Some(&mut total), Some(&mut free)) }.ok()?;
    (total > 0).then_some((total, free))
}

/// The drives that answer. A network drive that is gone can take half a minute to say so,
/// so each one is asked on its own thread and late answers are left out.
pub fn drives() -> Vec<Drive> {
    let mask = unsafe { GetLogicalDrives() };
    let (send, receive) = channel();
    for i in (0..26u8).filter(|i| mask >> i & 1 == 1) {
        let send = send.clone();
        std::thread::spawn(move || _ = send.send(drive((b'A' + i) as char)));
    }
    drop(send);
    let end = Instant::now() + Duration::from_millis(900);
    let mut out = Vec::new();
    while let Ok(answer) = receive.recv_timeout(end.saturating_duration_since(Instant::now())) {
        out.extend(answer);
    }
    out.sort_by(|a, b| a.root.cmp(&b.root));
    out
}

fn drive(letter: char) -> Option<Drive> {
    // No "there is no disk in the drive" message from Windows.
    unsafe { _ = SetThreadErrorMode(SEM_FAILCRITICALERRORS, None) };
    let root = PathBuf::from(format!("{letter}:\\"));
    let text = HSTRING::from(root.as_os_str());
    // 2 is a USB stick or card, 3 a built-in or external disk, 4 a network drive, 6 a RAM disk.
    let kind = unsafe { GetDriveTypeW(&text) };
    if !matches!(kind, 2 | 3 | 4 | 6) {
        return None;
    }
    let (total, free) = space(&root)?;
    let mut label = [0u16; 128];
    let named = unsafe { GetVolumeInformationW(&text, Some(&mut label), None, None, None, None) }.is_ok();
    let label = if named { String::from_utf16_lossy(&label).trim_end_matches('\0').to_string() } else { String::new() };
    let label = match (label.is_empty(), kind) {
        (false, _) => label,
        (_, 2) => "USB drive".into(),
        (_, 4) => "Network drive".into(),
        _ => "Local disk".into(),
    };
    Some(Drive { root, name: format!("{label} ({letter}:)"), total, free })
}

fn known(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let text = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok()?;
        let path = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        path.filter(|p| !p.is_empty()).map(PathBuf::from)
    }
}

pub fn guard() -> Guard {
    let mut g = Guard::default();
    for id in [&FOLDERID_Windows, &FOLDERID_ProgramData] {
        if let Some(p) = known(id) {
            g.close(&p, SYSTEM_FILE);
        }
    }
    for id in [&FOLDERID_ProgramFiles, &FOLDERID_ProgramFilesX86] {
        if let Some(p) = known(id) {
            g.close(&p, APP);
        }
    }
    // Swarf itself.
    if let Ok(p) = std::env::current_exe() {
        g.close(&p, "This is Swarf itself.");
    }
    for id in [
        &FOLDERID_UserProfiles, &FOLDERID_Profile, &FOLDERID_Public, &FOLDERID_Desktop, &FOLDERID_Documents,
        &FOLDERID_Downloads, &FOLDERID_Pictures, &FOLDERID_Music, &FOLDERID_Videos, &FOLDERID_LocalAppData,
        &FOLDERID_LocalAppDataLow, &FOLDERID_RoamingAppData, &FOLDERID_SkyDrive,
    ] {
        if let Some(p) = known(id) {
            g.keep(&p);
        }
    }
    g
}

/// Folders where copies are normal and belong to apps: they are left out when looking for duplicates.
pub fn app_folders() -> Vec<PathBuf> {
    [&FOLDERID_Windows, &FOLDERID_ProgramData, &FOLDERID_ProgramFiles, &FOLDERID_ProgramFilesX86, &FOLDERID_LocalAppData,
        &FOLDERID_LocalAppDataLow, &FOLDERID_RoamingAppData].into_iter().filter_map(known).collect()
}

pub fn pick_folder(owner: HWND) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        dialog.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST).ok()?;
        _ = dialog.SetTitle(w!("Choose a folder to scan"));
        dialog.Show(Some(owner)).ok()?;
        let text = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        path.map(PathBuf::from)
    }
}

/// Opens Explorer with the item selected.
pub fn reveal(path: &Path) -> bool {
    unsafe {
        let item = ILCreateFromPathW(&HSTRING::from(path.as_os_str()));
        if item.is_null() {
            return false;
        }
        let ok = SHOpenFolderAndSelectItems(item, None, 0).is_ok();
        ILFree(Some(item));
        ok
    }
}

pub fn open_recycle_bin(owner: HWND) {
    unsafe { ShellExecuteW(Some(owner), w!("open"), w!("shell:RecycleBinFolder"), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
}

pub fn copy_text(owner: HWND, text: &str) -> bool {
    const UNICODE_TEXT: u32 = 13;
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        if OpenClipboard(Some(owner)).is_err() {
            return false;
        }
        let ok = (|| {
            EmptyClipboard().ok()?;
            let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2).ok()?;
            let to = GlobalLock(memory).cast::<u16>();
            if to.is_null() {
                _ = GlobalFree(Some(memory));
                return None;
            }
            to.copy_from_nonoverlapping(wide.as_ptr(), wide.len());
            _ = GlobalUnlock(memory);
            // From here on the clipboard owns the memory.
            SetClipboardData(UNICODE_TEXT, Some(HANDLE(memory.0))).ok()
        })()
        .is_some();
        _ = CloseClipboard();
        ok
    }
}

pub fn prefers_light() -> bool {
    let (mut value, mut size) = (0u32, 4u32);
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    read.is_ok() && value == 1
}
