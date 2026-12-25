use crate::*;
use devbox_core::run_log::Rotation;
use devbox_protocol::Internal;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

#[path = "rotation.rs"]
mod rotation;

#[derive(Debug, Clone)]
pub struct ResolvedSource {
    pub source: LogSource,
    pub path: Option<PathBuf>,
}
pub fn validate_sources(sources: &[LogSource]) -> R<()> {
    if sources.is_empty() || sources.len() > MAX_SOURCES {
        return Err(ObserveError::InvalidInput.into());
    }
    for (i, source) in sources.iter().enumerate() {
        if sources[..i].contains(source) {
            return Err(ObserveError::InvalidInput.into());
        }
        let value = match source {
            LogSource::File { path } => path,
            LogSource::Run { run_id, .. } => run_id,
            LogSource::Container { id } => id,
        };
        if value.is_empty() || value.len() > 4096 || value.contains('\0') {
            return Err(ObserveError::InvalidInput.into());
        }
        if let LogSource::File { path } = source
            && !Path::new(path).is_absolute()
        {
            return Err(ObserveError::InvalidInput.into());
        }
        if let LogSource::Container { id } = source
            && (id.len() > 256
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                || !id.as_bytes()[0].is_ascii_alphanumeric())
        {
            return Err(ObserveError::InvalidInput.into());
        }
    }
    Ok(())
}
pub(crate) async fn canonical(path: &Path, roots: Option<&[PathBuf]>) -> R<PathBuf> {
    let path = tokio::fs::canonicalize(path)
        .await
        .map_err(|_| ObserveError::SourceUnavailable)?;
    if let Some(roots) = roots {
        let mut allowed = false;
        for root in roots {
            // Missing default vaults are not created; they become readable when present.
            if let Ok(root) = tokio::fs::canonicalize(root).await {
                allowed |= path.starts_with(root);
            }
        }
        if !allowed {
            return Err(ObserveError::FileOutsideRoots.into());
        }
    }
    if !tokio::fs::metadata(&path)
        .await
        .map_err(|_| ObserveError::SourceUnavailable)?
        .is_file()
    {
        return Err(ObserveError::SourceUnavailable.into());
    }
    Ok(path)
}
pub(crate) fn identity(meta: &std::fs::Metadata) -> String {
    use std::os::unix::fs::MetadataExt;
    format!("{}:{}", meta.dev(), meta.ino())
}

pub(crate) const MAX_DISCARD_LINE: usize = 64 * 1024 * 1024;

/// Returns the number of trailing bytes (0..=3) that form an incomplete valid UTF-8 sequence.
pub(crate) fn trailing_incomplete_utf8_len(bytes: &[u8]) -> usize {
    let start = bytes.len().saturating_sub(3);
    for i in start..bytes.len() {
        if let Err(err) = std::str::from_utf8(&bytes[i..])
            && err.valid_up_to() == 0
            && err.error_len().is_none()
        {
            return bytes.len() - i;
        }
    }
    0
}

/// A fixed chunk plus at most one physical line. Long foreign lines are consumed
/// completely and explicitly marked, never accumulated without a bound.
#[derive(Default)]
pub(crate) struct LineBuffer {
    bytes: Vec<u8>,
    overflow: bool,
    discarded: usize,
}
impl LineBuffer {
    pub(crate) fn push(&mut self, bytes: &[u8]) {
        let keep = bytes.len().min(MAX_LINE.saturating_sub(self.bytes.len()));
        self.bytes.extend_from_slice(&bytes[..keep]);
        let dropped = bytes.len() - keep;
        if dropped > 0 {
            self.overflow = true;
            self.discarded = self.discarded.saturating_add(dropped);
        }
    }
    pub(crate) fn take(&mut self) -> Vec<u8> {
        let mut bytes = std::mem::take(&mut self.bytes);
        self.discarded = 0;
        if std::mem::take(&mut self.overflow) {
            let cut = trailing_incomplete_utf8_len(&bytes);
            if cut > 0 {
                bytes.truncate(bytes.len() - cut);
            }
            bytes.extend_from_slice(b" [log line truncated]");
        }
        bytes
    }
    pub(crate) fn take_eof_utf8_safe(&mut self) -> Option<Vec<u8>> {
        if self.is_empty() {
            return None;
        }
        if self.overflow {
            return Some(self.take());
        }
        let incomplete = trailing_incomplete_utf8_len(&self.bytes);
        if incomplete == 0 {
            return Some(self.take());
        }
        if incomplete == self.bytes.len() {
            return None;
        }
        let split = self.bytes.len() - incomplete;
        let tail = self.bytes.split_off(split);
        let prefix = std::mem::replace(&mut self.bytes, tail);
        Some(prefix)
    }
    pub(crate) fn limit_exceeded(&self) -> bool {
        self.discarded > MAX_DISCARD_LINE
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.bytes.is_empty() && !self.overflow
    }
}
struct Continuation {
    file: tokio::fs::File,
    id: String,
    resume: rotation::Resume,
    refresh_again: bool,
}
pub(crate) struct FileSource {
    pub source: LogSource,
    path: PathBuf,
    real: PathBuf,
    roots: Option<Vec<PathBuf>>,
    file: tokio::fs::File,
    id: String,
    pub offset: u64,
    check_notice: bool,
    line: LineBuffer,
    chunk: Vec<u8>,
    used: usize,
    pub bytes_read: u64,
    continuation: Option<Continuation>,
}
pub(crate) fn open_regular_file(
    path: &Path,
) -> std::io::Result<(std::fs::File, std::fs::Metadata)> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "log source is not a regular file",
        ));
    }
    Ok((file, meta))
}

impl FileSource {
    pub(crate) async fn open(
        resolved: &ResolvedSource,
        roots: &[PathBuf],
        from: &LogFrom,
    ) -> R<Self> {
        let path = resolved.path.clone().ok_or(ObserveError::InvalidInput)?;
        let roots = matches!(resolved.source, LogSource::File { .. }).then(|| roots.to_vec());
        let real = canonical(&path, roots.as_deref()).await?;
        let open_path = real.clone();
        let (std_file, meta) = tokio::task::spawn_blocking(move || open_regular_file(&open_path))
            .await
            .map_err(|_| ObserveError::SourceUnavailable)?
            .map_err(|_| ObserveError::SourceUnavailable)?;
        let mut file = tokio::fs::File::from_std(std_file);
        let offset = match from {
            LogFrom::Tail(_) => meta.len(),
            LogFrom::Offset { offset } => (*offset).min(meta.len()),
        };
        let check_notice = matches!(resolved.source, LogSource::Run { .. })
            && offset < meta.len()
            && (1..Rotation::NOTICE_LIMIT).contains(&offset);
        file.seek(std::io::SeekFrom::Start(if check_notice {
            0
        } else {
            offset
        }))
        .await
        .internal("seek log source")?;
        Ok(Self {
            source: resolved.source.clone(),
            path,
            real,
            roots,
            file,
            id: identity(&meta),
            offset,
            check_notice,
            line: LineBuffer::default(),
            chunk: vec![],
            used: 0,
            bytes_read: 0,
            continuation: None,
        })
    }
    pub(crate) fn file_identity(&self) -> &str {
        &self.id
    }
    pub(crate) fn parents(&self) -> [&Path; 2] {
        [
            self.path.parent().expect("requested log parent"),
            self.real.parent().expect("canonical log parent"),
        ]
    }
    pub(crate) async fn refresh(&mut self) -> R<()> {
        if let Some(next) = &mut self.continuation {
            next.refresh_again = true;
            return Ok(());
        }
        self.refresh_path(matches!(self.source, LogSource::Run { .. }))
            .await
    }
    /// Diagnostics rebuild their parser and attempt state from the complete
    /// retained snapshot, including the attempt restored at the cut.
    pub(crate) async fn refresh_diagnostics(&mut self) -> R<()> {
        self.refresh_path(false).await
    }
    async fn refresh_path(&mut self, follow_run: bool) -> R<()> {
        let real = match canonical(&self.path, self.roots.as_deref()).await {
            Err(devbox_protocol::Fail::Domain(ObserveError::SourceUnavailable)) => return Ok(()),
            result => result?,
        };
        let meta = tokio::fs::metadata(&real)
            .await
            .internal("stat followed log")?;
        let replaced = identity(&meta) != self.id;
        if replaced || meta.len() < self.offset {
            let open_path = real.clone();
            let prev = if follow_run && replaced {
                Some(
                    self.file
                        .try_clone()
                        .await
                        .internal("clone previous log")?
                        .into_std()
                        .await,
                )
            } else {
                None
            };
            let offset = self.offset;
            let (std_file, id, resume) = tokio::task::spawn_blocking(move || {
                let (file, meta) = open_regular_file(&open_path)?;
                let resume = if let Some(prev) = prev {
                    rotation::resume(&prev, offset, &file, &meta)?
                } else {
                    None
                };
                Ok::<_, std::io::Error>((file, identity(&meta), resume))
            })
            .await
            .internal("reopen rotated log")?
            .map_err(|_| ObserveError::SourceUnavailable)?;
            let mut file = tokio::fs::File::from_std(std_file);
            if let Some(resume) = resume {
                file.seek(std::io::SeekFrom::Start(resume.offset))
                    .await
                    .internal("seek rotated log")?;
                self.continuation = Some(Continuation {
                    file,
                    id,
                    resume,
                    refresh_again: false,
                });
            } else {
                self.file = file;
                self.id = id;
                self.offset = 0;
                self.check_notice = false;
                self.line = LineBuffer::default();
                self.chunk.clear();
                self.used = 0;
            }
        }
        self.real = real;
        Ok(())
    }
    pub(crate) async fn next(&mut self) -> R<Option<LogLine>> {
        self.next_line(true).await
    }
    /// Diagnostics need a complete physical record; raw log display may expose
    /// an EOF fragment through next(). Keep this buffer until its LF arrives.
    pub(crate) async fn next_complete(&mut self) -> R<Option<LogLine>> {
        self.next_line(false).await
    }
    pub(crate) fn has_pending_line(&self) -> bool {
        !self.line.is_empty()
    }
    async fn next_line(&mut self, show_eof_fragment: bool) -> R<Option<LogLine>> {
        // Keep open() free of reads. Reuse the bounded prefix as the first
        // chunk and consume the requested offset unless it splits a notice.
        if self.check_notice {
            let n = (&mut self.file)
                .take(Rotation::NOTICE_LIMIT)
                .read_to_end(&mut self.chunk)
                .await
                .internal("read run log prefix")?;
            self.used = Rotation::display_offset(&self.chunk, self.offset, |ts| {
                chrono::DateTime::parse_from_rfc3339(ts).is_ok()
            }) as usize;
            self.offset = n as u64;
            self.bytes_read += n as u64;
            self.check_notice = false;
        }
        loop {
            if self.used < self.chunk.len() {
                let rest = &self.chunk[self.used..];
                let n = rest
                    .iter()
                    .position(|b| *b == b'\n')
                    .map_or(rest.len(), |i| i + 1);
                self.line.push(&rest[..n]);
                self.used += n;
                if self.line.limit_exceeded() {
                    return Err(ObserveError::LimitExceeded.into());
                }
                if rest[n - 1] == b'\n' {
                    return Ok(Some(crate::logs::parse(
                        &self.source,
                        &self.line.take(),
                        LogStream::Stdout,
                    )));
                }
            }
            let mut bytes = [0; 8192];
            let n = self
                .file
                .read(&mut bytes)
                .await
                .internal("read followed log")?;
            self.offset += n as u64;
            self.bytes_read += n as u64;
            self.chunk.clear();
            self.chunk.extend_from_slice(&bytes[..n]);
            self.used = 0;
            if n == 0 {
                if show_eof_fragment && let Some(bytes) = self.line.take_eof_utf8_safe() {
                    return Ok(Some(crate::logs::parse(
                        &self.source,
                        &bytes,
                        LogStream::Stdout,
                    )));
                }
                let Some(next) = self.continuation.take() else {
                    return Ok(None);
                };
                self.file = next.file;
                self.id = next.id;
                self.offset = next.resume.offset;
                if !next.resume.keep_fragment {
                    self.line = LineBuffer::default();
                }
                if next.refresh_again {
                    self.refresh().await?;
                }
                return Ok(Some(crate::logs::parse(
                    &self.source,
                    &next.resume.notice,
                    LogStream::System,
                )));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[tokio::test]
    async fn file_source_preserves_split_utf8_and_truncates_oversized_lines() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("live.log");
        // Write "hi" + first 2 bytes of '한' (0xED 0x95 0x9C).
        let han = "한".as_bytes();
        let mut initial = b"hi".to_vec();
        initial.extend_from_slice(&han[..2]);
        std::fs::write(&path, &initial).expect("write split utf8");
        let mut source = FileSource::open(
            &ResolvedSource {
                source: LogSource::File {
                    path: path.display().to_string(),
                },
                path: Some(path.clone()),
            },
            &[temp.path().into()],
            &LogFrom::Offset { offset: 0 },
        )
        .await
        .expect("open");
        let first = source.next().await.expect("next").expect("prefix");
        assert_eq!(first.text, "hi");
        assert!(source.next().await.expect("wait tail").is_none());

        let mut file = tokio::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .await
            .expect("append");
        file.write_all(&han[2..]).await.expect("rest");
        file.write_all(b"!\n").await.expect("nl");
        file.flush().await.expect("flush");
        let second = source.next().await.expect("completed").expect("han line");
        assert_eq!(second.text, "한!");

        // Line exceeding MAX_LINE is truncated rather than failing the stream.
        let mut long = vec![b'a'; MAX_LINE - 1];
        long.extend_from_slice(han);
        long.push(b'\n');
        file.write_all(&long).await.expect("write long");
        file.flush().await.expect("flush long");
        let truncated = source.next().await.expect("truncated ok").expect("line");
        assert!(truncated.text.ends_with(" [log line truncated]"));
        assert!(!truncated.text.contains('\u{FFFD}'));
    }

    #[test]
    fn line_buffer_reports_limit_exceeded_past_discard_cap() {
        let mut buf = LineBuffer::default();
        let chunk = vec![b'x'; 1024 * 1024];
        for _ in 0..4 {
            buf.push(&chunk);
        }
        assert!(buf.overflow);
        assert!(!buf.limit_exceeded());
        for _ in 0..65 {
            buf.push(&chunk);
        }
        assert!(buf.limit_exceeded());
    }

    #[cfg(unix)]
    #[test]
    fn open_regular_file_rejects_symlinks_without_following() {
        let dir = tempfile::tempdir().expect("tempdir");
        let real = dir.path().join("app.log");
        let link = dir.path().join("link.log");
        std::fs::write(&real, b"hello\n").expect("write");
        std::os::unix::fs::symlink(&real, &link).expect("symlink");
        assert!(open_regular_file(&real).is_ok());
        assert!(open_regular_file(&link).is_err());
    }
}

#[cfg(test)]
#[path = "rotation_tests.rs"]
mod rotation_tests;
