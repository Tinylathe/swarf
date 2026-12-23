//! What Swarf refuses to delete, whatever is asked.

use crate::tree::{DENIED, Id, REMOVED, ROOT, SHORTCUT, SYSTEM, Tree};
use std::path::Path;

pub const SYSTEM_FILE: &str = "Windows needs this, so Swarf won’t delete it.";
pub const APP: &str = "This belongs to an installed app. Uninstall the app in Windows Settings instead.";
pub const KEEP_FOLDER: &str = "Windows expects this folder. You can delete what is inside it.";
pub const WHOLE: &str = "Swarf won’t delete the whole place you scanned.";
pub const LINK: &str = "This is a link to another place. Delete the real folder there instead.";
pub const ODD_NAME: &str = "Windows could mistake this name for another file, so Swarf won’t delete it.";
pub const OLD_WINDOWS: &str = "Remove this in Windows Settings, under System, Storage, Temporary files.";

#[derive(Default)]
pub struct Guard {
    /// Nothing at or below these may be deleted.
    closed: Vec<(String, &'static str)>,
    /// These folders must stay, but their contents are the owner's.
    keep: Vec<String>,
}

fn key(path: &Path) -> String {
    let text = path.to_string_lossy().replace('/', "\\").to_lowercase();
    let text = match text.strip_prefix(r"\\?\unc\") {
        Some(share) => format!(r"\\{share}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_string(),
    };
    text.trim_end_matches('\\').to_string()
}

/// What comes after "c:" or "\\server\share", such as "\windows\fonts".
fn below_root(path: &str) -> &str {
    if path.as_bytes().get(1) == Some(&b':') {
        return &path[2..];
    }
    let Some(rest) = path.strip_prefix(r"\\") else { return "" };
    rest.match_indices('\\').nth(1).map_or("", |(i, _)| &rest[i..])
}

fn inside(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// True for what is already in the Recycle Bin of a drive.
pub fn in_the_bin(path: &Path) -> bool {
    inside(below_root(&key(path)), r"\$recycle.bin")
}

/// The same place, whatever the capitals.
pub fn same_place(a: &Path, b: &Path) -> bool {
    key(a) == key(b)
}

impl Guard {
    pub fn close(&mut self, path: &Path, why: &'static str) {
        self.closed.push((key(path), why));
    }

    pub fn keep(&mut self, path: &Path) {
        self.keep.push(key(path));
    }

    /// Why this path must stay, or `None` when deleting it is fine.
    pub fn refuses(&self, path: &Path) -> Option<&'static str> {
        let p = key(path);
        let top = below_root(&p);
        if top.is_empty() {
            return Some(WHOLE);
        }
        // Windows drops a dot or a space at the end, so "a.txt." would delete "a.txt".
        if top.split('\\').any(|part| part.ends_with(['.', ' '])) {
            return Some(ODD_NAME);
        }
        // Names that belong to Windows at the top of any drive, also on a drive with a second Windows.
        const TOPS: [&str; 14] = [
            r"\windows", r"\system volume information", r"\$recycle.bin", r"\boot", r"\efi", r"\recovery", r"\$winreagent",
            r"\$sysreset", r"\config.msi", r"\bootmgr", r"\pagefile.sys", r"\swapfile.sys", r"\hiberfil.sys", r"\bootnxt",
        ];
        if TOPS.iter().any(|t| inside(top, t)) {
            return Some(SYSTEM_FILE);
        }
        if inside(top, r"\windows.old") || inside(top, r"\$windows.~bt") || inside(top, r"\$windows.~ws") {
            return Some(OLD_WINDOWS);
        }
        if [r"\program files", r"\program files (x86)"].iter().any(|t| inside(top, t)) {
            return Some(APP);
        }
        for (folder, why) in &self.closed {
            if inside(&p, folder) {
                return Some(why);
            }
        }
        // The folder itself, or a folder above it.
        if self.keep.iter().chain(self.closed.iter().map(|c| &c.0)).any(|k| inside(k, &p)) {
            return Some(KEEP_FOLDER);
        }
        None
    }

    /// The same question for something in the tree, which also knows its flags.
    pub fn refuses_node(&self, tree: &Tree, id: Id) -> Option<&'static str> {
        let flags = tree.node(id).flags;
        match () {
            _ if id == ROOT => Some(WHOLE),
            _ if flags & SHORTCUT != 0 => Some(LINK),
            _ if flags & SYSTEM != 0 && !tree.is_dir(id) => Some(SYSTEM_FILE),
            _ if flags & (REMOVED | DENIED) != 0 => Some("Swarf can’t read this, so it won’t delete it."),
            _ => self.refuses(&tree.path(id)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard() -> Guard {
        let mut g = Guard::default();
        g.close(Path::new(r"C:\Windows"), SYSTEM_FILE);
        g.close(Path::new(r"C:\Program Files"), APP);
        g.keep(Path::new(r"C:\Users\sam"));
        g.keep(Path::new(r"C:\Users\sam\Documents"));
        g.keep(Path::new(r"C:\Users\sam\AppData\Local"));
        g
    }

    #[test]
    fn system_places_are_closed() {
        let g = guard();
        for p in [r"C:\", r"C:", r"D:\", r"C:\Windows", r"c:\windows\System32\a.dll", r"\\?\C:\Windows\x", r"C:/Windows/x",
            r"D:\System Volume Information\x", r"C:\$Recycle.Bin", r"C:\Program Files\App\big.dat", r"C:\Windows.old\Users",
            r"D:\Work\a.txt.", r"D:\Work \a.txt", r"D:\Work\..\Windows", r"D:\Program Files\App", r"E:\Windows\System32", r"\\?\UNC\pc\c$\Windows\x", r"\\pc\c$\Program Files (x86)\x",
            r"\\server\share", r"\\?\UNC\server\share\", r"C:\pagefile.sys", r"C:\Users", r"C:\Users\sam", r"C:\Users\Sam\Documents\", r"C:\Users\sam\AppData"] {
            assert!(g.refuses(Path::new(p)).is_some(), "{p} should be refused");
        }
    }

    #[test]
    fn the_bin_is_known_by_any_capitals() {
        assert!(in_the_bin(Path::new(r"D:\$RECYCLE.BIN\S-1-5\$R1.mp4")) && in_the_bin(Path::new(r"C:\$Recycle.Bin")));
        assert!(!in_the_bin(Path::new(r"D:\Films\$RECYCLE.BIN copy\a.mp4")));
        assert!(same_place(Path::new(r"C:\WINDOWS"), Path::new(r"C:\Windows\")));
    }

    #[test]
    fn own_files_are_open() {
        let g = guard();
        for p in [r"C:\Users\sam\Documents\old.pdf", r"C:\Users\sam\Downloads", r"C:\WindowsStuff\a", r"D:\Games",
            r"C:\Users\sam\AppData\Local\cache", r"\\server\share\films", r"\\?\UNC\server\share\films", r"D:\Work\Windows\a", r"C:\Program Files Backup", r"D:\boots\a"] {
            assert_eq!(g.refuses(Path::new(p)), None, "{p} should be allowed");
        }
    }
}
