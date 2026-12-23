//! Really deletes, but only files made by the test itself.
use std::fs;
use std::path::Path;

use diskcanopy::sys;

fn bytes(p: &Path) -> Vec<u8> {
    sys::path_bytes(p.as_os_str())
}

/// Creates a link, or returns false where only administrators may do that.
fn link(target: &Path, at: &Path) -> bool {
    #[cfg(windows)]
    let r = std::os::windows::fs::symlink_dir(target, at);
    #[cfg(unix)]
    let r = std::os::unix::fs::symlink(target, at);
    r.is_ok()
}

#[test]
fn deleting_for_good_takes_exactly_what_was_chosen() {
    let t = tempfile::tempdir().unwrap();
    let keep = t.path().join("keep");
    let gone = t.path().join("gone ملف");
    fs::create_dir_all(gone.join("deep/er")).unwrap();
    fs::create_dir_all(&keep).unwrap();
    fs::write(keep.join("precious.txt"), "x").unwrap();
    fs::write(gone.join("deep/er/file.txt"), "x").unwrap();
    fs::write(t.path().join("single.txt"), "x").unwrap();
    // A link inside, and one that is deleted itself: what they point to must stay.
    let linked = link(&keep, &gone.join("inside")) && link(&keep, &t.path().join("alone"));
    let mut paths = vec![bytes(&gone), bytes(&t.path().join("single.txt"))];
    if linked {
        paths.push(bytes(&t.path().join("alone")));
    }
    sys::remove(&paths, true, 0).unwrap();
    assert!(!gone.exists() && !t.path().join("single.txt").exists());
    assert!(!sys::exists(&bytes(&t.path().join("alone"))));
    assert!(keep.join("precious.txt").exists());
}

#[test]
fn a_missing_file_is_not_a_success_that_breaks_anything() {
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("a.txt"), "x").unwrap();
    let _ = sys::remove(&[bytes(&t.path().join("missing")), bytes(&t.path().join("a.txt"))], true, 0);
    assert!(!t.path().join("a.txt").exists());
}

/// Fills the real trash of the computer, so it only runs where that is wanted.
#[test]
fn the_trash_takes_files_and_folders() {
    if std::env::var_os("DISKCANOPY_REAL_TRASH").is_none() {
        return eprintln!("skipped: set DISKCANOPY_REAL_TRASH=1 to try the real trash");
    }
    let t = tempfile::tempdir().unwrap();
    let (file, folder) = (t.path().join("diskcanopy test ملف.txt"), t.path().join("diskcanopy test folder"));
    fs::write(&file, "x").unwrap();
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("inside.txt"), "x").unwrap();
    sys::remove(&[bytes(&file), bytes(&folder)], false, 0).unwrap();
    assert!(!file.exists() && !folder.exists());
    let home = std::env::home_dir().unwrap();
    let trash = if cfg!(target_os = "macos") {
        home.join(".Trash")
    } else if cfg!(target_os = "linux") {
        home.join(".local/share/Trash/files")
    } else {
        return; // the Recycle Bin gives its files other names
    };
    assert!(trash.join("diskcanopy test ملف.txt").exists() && trash.join("diskcanopy test folder/inside.txt").exists());
}

#[test]
fn important_places_are_protected() {
    let p = sys::protected();
    let home = std::env::home_dir().unwrap();
    for f in ["", "Desktop", "Documents"] {
        assert!(p.has(&bytes(&home.join(f))), "{f}");
    }
    assert!(p.has(&bytes(home.parent().unwrap())));
    let system: &[&str] = if cfg!(windows) {
        &["C:\\", "C:\\Windows", "C:\\Windows\\System32\\kernel32.dll", "C:\\Program Files", "C:\\Users"]
    } else {
        &["/", "/usr", "/usr/bin/env", "/bin", "/etc/hosts", "/var/log", "/dev/null", "/usr/share/../share"]
    };
    for f in system {
        assert!(p.has(f.as_bytes()), "{f}");
    }
    for own in ["Downloads/film.mp4", "Documents/letter.txt", "projects"] {
        assert!(!p.has(&bytes(&home.join(own))), "{own}");
    }
    assert!(!p.has(&bytes(&tempfile::tempdir().unwrap().path().join("x"))));
}
