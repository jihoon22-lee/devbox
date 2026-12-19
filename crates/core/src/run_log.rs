//! Shared system-record boundary for one run invocation (stdout cannot forge it).
const PREFIX: &str = "실행 시도 시작: ";
pub fn attempt_marker(attempt: &str) -> String {
    format!("{PREFIX}{attempt}")
}
pub fn parse_attempt_marker(text: &str) -> Option<&str> {
    let id = text.strip_prefix(PREFIX)?;
    (!id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')))
    .then_some(id)
}

pub const ROTATION_NOTICE: &str = "로그 크기 제한으로 회전했습니다";

/// The third field of a rotation record carries byte coordinates. Positions
/// count the original writes, excluding rotation notices and restored attempts.
/// Older files without coordinates are still valid roots of a new sequence.
#[derive(Clone, Copy, Debug)]
pub struct Rotation {
    pub origin: u128,
    pub inode: u64,
    pub start: u64,
    pub end: u64,
    pub attempt: Option<u64>,
}

impl Rotation {
    // Longer than the maximum encoded notice, including its timestamp and LF.
    pub const NOTICE_LIMIT: u64 = 256;

    /// A saved offset can land inside a new notice after a rename. Start at
    /// its beginning so readers decode the system record and hide coordinates.
    /// Leave ordinary record fragments and the first byte after the LF alone.
    pub fn display_offset(prefix: &[u8], offset: u64, valid_timestamp: fn(&str) -> bool) -> u64 {
        if let Some(lf) = prefix.iter().position(|&b| b == b'\n')
            && offset <= lf as u64
            && let Ok(line) = std::str::from_utf8(&prefix[..lf])
            && let Some((ts, text)) = line.split_once("\ts\t")
            && valid_timestamp(ts)
            && Self::parse(text).is_some()
        {
            0
        } else {
            offset
        }
    }

    pub fn text(self) -> String {
        let attempt = self
            .attempt
            .map_or_else(|| "-".into(), |n| format!("{n:x}"));
        format!(
            "{ROTATION_NOTICE}\tr1:{:x}:{:x}:{:x}:{:x}:{attempt}",
            self.origin, self.inode, self.start, self.end
        )
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut fields = text
            .strip_prefix(ROTATION_NOTICE)?
            .strip_prefix("\tr1:")?
            .split(':');
        let origin = u128::from_str_radix(fields.next()?, 16).ok()?;
        let inode = u64::from_str_radix(fields.next()?, 16).ok()?;
        let start = u64::from_str_radix(fields.next()?, 16).ok()?;
        let end = u64::from_str_radix(fields.next()?, 16).ok()?;
        let attempt = match fields.next()? {
            "-" => None,
            s => Some(u64::from_str_radix(s, 16).ok()?),
        };
        (fields.next().is_none() && start <= end && attempt.is_none_or(|n| n < start)).then_some(
            Self {
                origin,
                inode,
                start,
                end,
                attempt,
            },
        )
    }
}

#[cfg(unix)]
pub struct LogLayout {
    pub rotation: Rotation,
    pub notice_len: u64,
    pub data_offset: u64,
}

#[cfg(unix)]
impl LogLayout {
    /// Use positional reads to avoid moving a live reader's or writer's cursor.
    pub fn read(
        file: &std::fs::File,
        meta: &std::fs::Metadata,
        valid_timestamp: fn(&str) -> bool,
    ) -> std::io::Result<Self> {
        use std::os::unix::fs::{FileExt, MetadataExt};
        let mut prefix = [0; 512];
        let n = meta.len().min(prefix.len() as u64) as usize;
        file.read_exact_at(&mut prefix[..n], 0)?;
        let mut lines = prefix[..n].split_inclusive(|&b| b == b'\n');
        let mut system_line = || {
            let bytes = lines.next()?;
            let text = std::str::from_utf8(bytes.strip_suffix(b"\n")?).ok()?;
            let (ts, text) = text.split_once("\ts\t")?;
            valid_timestamp(ts).then_some((bytes.len() as u64, text.trim_end_matches('\r')))
        };
        if let Some((notice_len, text)) = system_line()
            && let Some(rotation) = Rotation::parse(text)
            && rotation.inode == meta.ino()
        {
            let attempt_len = if rotation.attempt.is_some() {
                system_line().and_then(|(len, s)| parse_attempt_marker(s).map(|_| len))
            } else {
                Some(0)
            };
            if let Some(len) = attempt_len {
                let data_offset = notice_len + len;
                let data_len = meta.len() - data_offset;
                if rotation
                    .start
                    .checked_add(data_len)
                    .is_some_and(|end| end >= rotation.end)
                {
                    return Ok(Self {
                        rotation,
                        notice_len,
                        data_offset,
                    });
                }
            }
        }
        // Reusing the original inode after unlink must not join unrelated runs.
        let birth = meta
            .created()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |t| t.as_nanos() as u64);
        Ok(Self {
            rotation: Rotation {
                origin: (u128::from(meta.ino()) << 64) | u128::from(birth),
                inode: meta.ino(),
                start: 0,
                end: 0,
                attempt: None,
            },
            notice_len: 0,
            data_offset: 0,
        })
    }

    pub fn position(&self, offset: u64) -> u64 {
        if offset < self.data_offset {
            // The only payload in the header is the restored attempt.
            self.rotation.attempt.expect("restored attempt position")
        } else {
            self.rotation.start + (offset - self.data_offset)
        }
    }
}
