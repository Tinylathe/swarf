//! Tests on real files, in a new folder of the temporary directory.

use std::fs;
use std::path::PathBuf;
use swarf::tree::{ROOT, SHORTCUT};
use swarf::{dupes, scan};

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Temp {
        let path = std::env::temp_dir().join(format!("swarf-test-{}-{name}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Temp(path)
    }
    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}

fn scan(t: &Temp) -> scan::Scan {
    let (root, links) = scan::prepare(&t.0).unwrap();
    let s = scan::Scan::start(root, links);
    s.wait();
    s
}

fn noise(seed: u8, len: usize) -> Vec<u8> {
    let mut x = u32::from(seed) + 1;
    (0..len).map(|_| { x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (x >> 24) as u8 }).collect()
}

#[test]
fn finds_every_file_even_in_deep_folders() {
    let t = Temp::new("deep");
    let mut dir = String::new();
    for i in 0..30 {
        dir += &format!("a-rather-long-folder-name-{i}/");
        t.write(&format!("{dir}été-{i}.txt"), &noise(i, 5000));
    }
    fs::create_dir(t.0.join("empty")).unwrap();
    let s = scan(&t);
    let tree = s.tree.read().unwrap();
    assert_eq!(tree.node(ROOT).files, 30);
    assert_eq!(tree.denied, 0);
    let mut total = 0;
    tree.each_file(ROOT, |id, _| {
        total += tree.length(id);
        assert!(tree.path(id).exists(), "{:?} should be a real path", tree.path(id));
    });
    assert_eq!(total, 30 * 5000);
    assert!(tree.node(ROOT).size >= 30 * 4096, "{}", tree.node(ROOT).size);
}

#[test]
fn hard_links_are_not_counted_twice() {
    let t = Temp::new("links");
    let one = t.write("one.bin", &noise(1, 200_000));
    if fs::hard_link(&one, t.0.join("two.bin")).is_err() {
        return;
    }
    let (_, links) = scan::prepare(&t.0).unwrap();
    let s = scan(&t);
    let size = s.tree.read().unwrap().node(ROOT).size;
    if links {
        assert!(size < 300_000, "{size} means it was counted twice");
        assert!(dupes::find(&s.tree, ROOT, 1, &|_| false, &Default::default()).is_empty());
    }
}

#[test]
fn links_to_other_folders_are_not_followed() {
    let t = Temp::new("junction");
    t.write("real/file.bin", &noise(1, 50_000));
    #[cfg(windows)]
    let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(t.0.join("again")).arg(t.0.join("real")).output().is_ok_and(|o| o.status.success());
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(t.0.join("real"), t.0.join("again")).is_ok();
    if !made || !t.0.join("again").exists() {
        return;
    }
    let s = scan(&t);
    let tree = s.tree.read().unwrap();
    assert_eq!(tree.node(ROOT).files - u32::from(cfg!(unix)), 1);
    assert!(tree.children(ROOT).any(|c| tree.name(c) == "again" && tree.node(c).flags & SHORTCUT != 0));
}

#[test]
fn duplicates_are_exact() {
    let t = Temp::new("dupes");
    let a = noise(1, 700_000);
    let mut almost = a.clone();
    almost[400_001] ^= 1; // Same length and same samples, one bit different.
    t.write("a.bin", &a);
    t.write("copy/a (1).bin", &a);
    t.write("copy/deeper/a.bin", &a);
    t.write("almost.bin", &almost);
    t.write("small-1.txt", b"same");
    t.write("small-2.txt", b"same");
    t.write("skip/a.bin", &a);
    let s = scan(&t);
    let skip = |p: &std::path::Path| p.ends_with("skip");
    let found = dupes::find(&s.tree, ROOT, 1000, &skip, &Default::default());
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].files.len(), found[0].extra()), (3, 1_400_000));
    let all = dupes::find(&s.tree, ROOT, 1, &skip, &Default::default());
    assert_eq!(all.iter().map(|g| g.files.len()).collect::<Vec<_>>(), [3, 2]);
    assert!(dupes::still_equal(&t.0.join("a.bin"), &t.0.join("copy/a (1).bin")));
    assert!(!dupes::still_equal(&t.0.join("a.bin"), &t.0.join("almost.bin")));
    assert!(!dupes::still_equal(&t.0.join("a.bin"), &t.0.join("a.bin")), "a file is not its own copy");
}

#[test]
fn a_drive_in_quotes_is_still_the_drive() {
    let named = |given: &str| scan::from_argument(given.as_ref()).display().to_string();
    // Swarf.exe "D:\"
    assert_eq!(named("D:\""), "D:\\");
    assert_eq!(named("D:"), "D:\\");
    assert_eq!(named("D:\\"), "D:\\");
    // Swarf.exe "D:\My films\"
    assert_eq!(named("D:\\My films\""), "D:\\My films");
    assert_eq!(named("D:\\My films"), "D:\\My films");
    assert_eq!(named("."), ".");
}

#[test]
fn stopping_ends_quickly_and_a_missing_folder_is_an_error() {
    let t = Temp::new("stop");
    t.write("x", b"x");
    let (root, links) = scan::prepare(&t.0).unwrap();
    let s = scan::Scan::start(root, links);
    s.stop();
    s.wait();
    assert!(s.is_partial());
    assert!(scan::prepare(&t.0.join("nope")).is_err());
    assert!(scan::prepare(&t.0.join("x")).is_err());
}
