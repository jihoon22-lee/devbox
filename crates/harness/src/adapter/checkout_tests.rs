use super::checkout::{Seen, seen};
use std::fs;
use std::os::unix::fs::symlink;

#[test]
fn a_way_through_a_file_is_not_there() {
    let folder = tempfile::tempdir().expect("folder");
    let root = fs::canonicalize(folder.path()).expect("real path");
    fs::write(root.join("file"), "").expect("file");
    fs::create_dir_all(root.join("other")).expect("folder");
    let at = |path: &str| seen(&root.join(path)).expect("readable");
    // The kernel says "not a directory" to each of these, whatever stands behind.
    for (link, to) in [
        ("a", "file/../other"),
        ("x", "file/.."),
        ("y", "file/"),
        ("z", "file/."),
    ] {
        symlink(to, root.join(link)).expect("link");
        assert!(fs::metadata(root.join(link)).is_err(), "{to}");
        assert_eq!(at(link), Seen::Unsure, "{to}");
    }
    for path in ["file/..", "file/../other", "file/", "file/."] {
        assert_eq!(at(path), Seen::Absent, "{path}");
    }
    symlink("other/", root.join("ok")).expect("link");
    for path in ["other/", "other/.", "other/..", "ok", "ok/", "file"] {
        assert_eq!(at(path), Seen::There, "{path}");
    }
}
