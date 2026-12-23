//! Deleting, on a real Windows with a real Recycle Bin.
#![cfg(windows)]

use std::fs;
use std::path::{Path, PathBuf};
use swarf::guard::{APP, Guard};
use std::time::{Duration, SystemTime};
use swarf::recycle::{Outcome, Seen, Wish, recycle};
use windows::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
use windows::core::HSTRING;

fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("swarf-bin-{}-{name}", std::process::id()));
    fs::create_dir_all(&path).unwrap();
    fs::canonicalize(path).unwrap()
}

fn in_the_bin() -> i64 {
    let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe { SHQueryRecycleBinW(&HSTRING::from("C:\\"), &mut info) }.unwrap();
    info.i64NumItems
}

/// The path as Swarf shows it, without the `\\?\` that Windows adds.
fn plain(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().trim_start_matches(r"\\?\"))
}

/// Deletes `path` as if the scan had just seen it. `len` pretends that the scan saw another length.
fn one(path: &Path, kept: Option<&Path>, len: Option<u64>, guard: &Guard) -> Outcome {
    let seen = if path.is_dir() {
        Seen::Folder { files: len.unwrap_or_else(|| files_in(path)) as u32 }
    } else {
        let meta = fs::metadata(path).unwrap();
        file_seen(len.unwrap_or(meta.len()), meta.modified().unwrap(), SystemTime::now())
    };
    go(path, kept, seen, guard)
}

fn go(path: &Path, kept: Option<&Path>, seen: Seen, guard: &Guard) -> Outcome {
    recycle(&[Wish { path: plain(path), kept: kept.map(plain), seen }], guard, None).remove(0)
}

fn file_seen(len: u64, changed: SystemTime, scanned: SystemTime) -> Seen {
    let day = changed.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs() / 86_400;
    Seen::File { len, day: day as u16, scanned }
}

fn files_in(path: &Path) -> u64 {
    fs::read_dir(path).unwrap().flatten().map(|e| if e.path().is_dir() { files_in(&e.path()) } else { 1 }).sum()
}

fn refused(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Refused(_))
}

/// One test, because the number of things in the bin is shared.
#[test]
fn only_moves_to_the_bin_and_only_when_it_should() {
    let guard = Guard::default();
    let dir = folder("a");
    let before = in_the_bin();

    let file = dir.join("old film, é.mp4");
    fs::write(&file, b"film").unwrap();
    assert_eq!(one(&file, None, Some(4), &guard), Outcome::Moved);
    assert!(!file.exists());
    assert_eq!(in_the_bin(), before + 1, "the file should be in the bin");

    let inner = dir.join("folder/inside");
    fs::create_dir_all(&inner).unwrap();
    fs::write(inner.join("a.txt"), b"a").unwrap();
    assert_eq!(one(&dir.join("folder"), None, None, &guard), Outcome::Moved);
    assert!(!dir.join("folder").exists());
    assert_eq!(in_the_bin(), before + 2, "a folder goes to the bin as one item");

    // A copy only goes when its twin is still there and still the same.
    let (a, b) = (dir.join("a.bin"), dir.join("b.bin"));
    fs::write(&a, b"same").unwrap();
    fs::write(&b, b"diff").unwrap();
    assert!(refused(&one(&a, Some(&b), Some(4), &guard)));
    assert!(refused(&one(&a, Some(&dir.join("gone.bin")), Some(4), &guard)));
    assert!(refused(&one(&a, Some(&a), Some(4), &guard)), "a file is not its own copy");
    assert!(a.exists());
    fs::write(&b, b"same").unwrap();
    assert_eq!(one(&a, Some(&b), Some(4), &guard), Outcome::Moved);
    assert!(!a.exists() && b.exists());

    // Changed since the scan: another length, or the same length but written later.
    assert!(refused(&one(&b, None, Some(999), &guard)));
    let now = SystemTime::now();
    assert!(refused(&go(&b, None, file_seen(4, now, now - Duration::from_secs(3600)), &guard)), "written after the scan");
    assert!(refused(&go(&b, None, file_seen(4, now - Duration::from_secs(5 * 86_400), now), &guard)), "another day");
    assert!(b.exists());

    // A folder that got more files, or that is a file now.
    let grown = dir.join("grown");
    fs::create_dir_all(&grown).unwrap();
    fs::write(grown.join("one"), b"1").unwrap();
    fs::write(grown.join("two"), b"2").unwrap();
    assert!(refused(&one(&grown, None, Some(1), &guard)));
    assert!(refused(&go(&b, None, Seen::Folder { files: 1 }, &guard)));
    assert!(grown.exists() && b.exists());

    // Closed places stay closed here too, whatever the window thinks.
    let mut closed = Guard::default();
    closed.close(&plain(&dir), APP);
    assert_eq!(one(&b, None, None, &closed), Outcome::Refused(APP.into()));
    assert!(b.exists());

    // In use by a program: Windows refuses, nothing is lost.
    {
        use std::os::windows::fs::OpenOptionsExt;
        let _open = fs::OpenOptions::new().read(true).share_mode(1).open(&b).unwrap();
        assert!(refused(&one(&b, None, None, &guard)));
        assert!(b.exists());
    }

    // Through a network share there is no bin, so deleting would be final. It must not happen.
    let there = plain(&b).to_string_lossy().replacen("C:", r"\\localhost\C$", 1);
    if Path::new(&there).exists() {
        let outcome = one(Path::new(&there), None, None, &guard);
        assert!(refused(&outcome), "{outcome:?}");
        assert!(b.exists(), "a file without a bin must stay");
        println!("network share: {outcome:?}");
    } else {
        println!("network share: not available, not tested");
    }
    fs::remove_dir_all(&dir).unwrap();
}
