//! The last check before a copy is deleted.

use std::fs;
use swarf::dupes::still_equal;

#[test]
fn a_link_is_not_a_copy() {
    let dir = std::env::temp_dir().join(format!("swarf-copies-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let (a, b, link) = (dir.join("a"), dir.join("b"), dir.join("link"));
    fs::write(&a, b"same").unwrap();
    fs::write(&b, b"same").unwrap();
    assert!(still_equal(&a, &b));
    assert!(!still_equal(&a, &a));
    assert!(!still_equal(&a, &dir.join("gone")));
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&a, &link);
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_file(&a, &link);
    if linked.is_ok() {
        assert!(!still_equal(&a, &link), "deleting the file would leave only a broken link");
    }
    fs::remove_dir_all(&dir).unwrap();
}
