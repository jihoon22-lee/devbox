//! Only the file identity accompanies a stored turn. Size and time describe one read.
use super::{Deserialize, Path, Serialize};
use std::fs::Metadata;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FileId {
    #[cfg(unix)]
    identity: (u64, u64),
    created: Option<std::time::SystemTime>,
}

fn milliseconds(time: std::time::SystemTime) -> Option<i64> {
    let elapsed = time.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(elapsed.as_millis()).ok()
}

impl FileId {
    pub(crate) fn existed_before(&self, ms: i64) -> bool {
        self.created
            .and_then(milliseconds)
            .is_some_and(|at| at < ms)
    }

    pub(crate) fn matches(&self, other: &Self) -> bool {
        #[cfg(not(unix))]
        if self.created.is_none() {
            return false;
        }
        self == other
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Stamp {
    pub file: FileId,
    #[serde(skip)]
    pub usage_after_start: bool,
    #[serde(skip)]
    pub len: u64,
    #[serde(skip)]
    pub modified_ms: Option<i64>,
    #[cfg(unix)]
    #[serde(skip)]
    pub changed_ms: i64,
}

impl Stamp {
    pub(super) fn new(meta: &Metadata) -> Self {
        Self {
            file: FileId {
                #[cfg(unix)]
                identity: (meta.dev(), meta.ino()),
                created: meta.created().ok().filter(|t| *t >= std::time::UNIX_EPOCH),
            },
            usage_after_start: false,
            len: meta.len(),
            modified_ms: meta.modified().ok().and_then(milliseconds),
            #[cfg(unix)]
            changed_ms: meta
                .ctime()
                .saturating_mul(1000)
                .saturating_add(meta.ctime_nsec() / 1_000_000),
        }
    }

    /// Preserve the offset boundary even when Codex is still writing the final line.
    /// Only the already bound file is eligible, with the same path checks as a read.
    pub(crate) fn bound(root: &Path, path: &Path) -> Option<Self> {
        if !path.starts_with(root) {
            return None;
        }
        super::safe_path(path).ok()?;
        let meta = std::fs::symlink_metadata(path).ok()?;
        meta.is_file().then(|| Self::new(&meta))
    }
}
