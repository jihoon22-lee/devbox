//! Pick the containing mount without resolving or opening the requested folder.
use std::{
    collections::HashMap,
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::Path,
    sync::{Arc, LazyLock, Mutex, Weak},
};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

type Mounts = HashMap<u64, Weak<AsyncMutex<()>>>;
static MOUNTS: LazyLock<Mutex<Mounts>> = LazyLock::new(Default::default);

pub(super) async fn reserve(path: &Path) -> OwnedMutexGuard<()> {
    // Unknown mounts share one lane. Never wait for a mount with a global permit.
    let table = tokio::fs::read("/proc/self/mountinfo")
        .await
        .unwrap_or_default();
    let id = containing(&table, path).unwrap_or_default();
    let mount = {
        let mut mounts = MOUNTS.lock().expect("folder mounts");
        mounts.retain(|_, lock| lock.strong_count() > 0);
        let entry = mounts.entry(id).or_default();
        entry.upgrade().unwrap_or_else(|| {
            let lock = Arc::new(AsyncMutex::new(()));
            *entry = Arc::downgrade(&lock);
            lock
        })
    };
    mount.lock_owned().await
}

fn containing(table: &[u8], path: &Path) -> Option<u64> {
    table
        .split(|&c| c == b'\n')
        .filter_map(|line| {
            let mut fields = line.split(|&c| c == b' ');
            let id = std::str::from_utf8(fields.next()?).ok()?.parse().ok()?;
            let field = fields.nth(3)?;
            let mut point = Vec::new();
            let mut raw = field;
            while let Some((&c, rest)) = raw.split_first() {
                if c == b'\\' {
                    let escaped = std::str::from_utf8(rest.get(..3)?).ok()?;
                    point.push(u8::from_str_radix(escaped, 8).ok()?);
                    raw = &rest[3..];
                } else {
                    point.push(c);
                    raw = rest;
                }
            }
            path.starts_with(OsStr::from_bytes(&point))
                .then_some((point.len(), id))
        })
        .max_by_key(|(len, _)| *len)
        .map(|(_, id)| id)
}

#[test]
fn longest_mount_component_wins_even_with_escaped_spaces() {
    let table = b"1 0 0:1 / / rw\n2 1 0:2 / /mnt/slow rw\n3 2 0:3 / /mnt/slow/a\\040b rw\n";
    assert_eq!(containing(table, Path::new("/mnt/slow/a b/x")), Some(3));
    assert_eq!(containing(table, Path::new("/mnt/slow/other")), Some(2));
    assert_eq!(containing(table, Path::new("/mnt/slower")), Some(1));
}
