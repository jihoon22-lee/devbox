use crate::{
    container::ContainerSource,
    logs::Filter,
    sources::{canonical, identity, open_regular_file},
    *,
};
use devbox_protocol::Internal;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
};
use tokio_util::sync::CancellationToken;
const PAGE_BYTES: usize = 768 * 1024;
const SCAN_BYTES: u64 = 8 * 1024 * 1024;
// Even a single byte can be a record with a timestamp and source to parse.
const SCAN_ROWS: usize = 65_536;

#[cfg(test)]
#[path = "reverse_tests.rs"]
mod tests;

struct Reverse {
    file: File,
    cursor: SourceCursor,
    scanned: u64,
    rows_left: usize,
    scan_floor: u64,
    block_start: u64,
    block: Vec<u8>,
}
impl Reverse {
    fn open(
        path: PathBuf,
        source: LogSource,
        stream: LogStream,
        before: Option<&SourceCursor>,
    ) -> R<Self> {
        let (mut file, meta) =
            open_regular_file(&path).map_err(|_| ObserveError::SourceUnavailable)?;
        // A stable first-line prefix distinguishes replacement/rotation of Docker
        // snapshots without depending on temporary file inode or read timestamps.
        let mut prefix = [0u8; 128];
        let n = file.read(&mut prefix).internal("fingerprint log")?;
        let end = prefix[..n]
            .iter()
            .position(|b| *b == b'\n')
            .map_or(n, |i| i + 1);
        let base = if matches!(source, LogSource::Container { .. }) {
            "container".into()
        } else {
            identity(&meta)
        };
        let identity = format!("{base}:{:x}", Sha256::digest(&prefix[..end]));
        let offset = if let Some(before) = before {
            if before.source != source
                || before.stream != stream
                || (before.offset > 0
                    && (before.identity != identity || before.offset > meta.len()))
            {
                return Err(ObserveError::InvalidCursor.into());
            }
            before.offset
        } else {
            meta.len()
        };
        Ok(Self {
            file,
            cursor: SourceCursor {
                source,
                stream,
                identity,
                offset,
            },
            scanned: 0,
            rows_left: SCAN_ROWS,
            scan_floor: offset.saturating_sub(SCAN_BYTES),
            block_start: offset,
            block: Vec::new(),
        })
    }
    /// Reuse the unread prefix of the last block. A short row must not charge
    /// the same block to the request budget all over again.
    fn read_before(&mut self, end: u64) -> R<&[u8]> {
        if end <= self.block_start || end - self.block_start > self.block.len() as u64 {
            let start = end.saturating_sub(8192);
            let size = end - start;
            if self.scanned + size > crate::sources::MAX_DISCARD_LINE as u64 {
                return Err(ObserveError::LimitExceeded.into());
            }
            self.block.resize(size as usize, 0);
            self.file
                .seek(SeekFrom::Start(start))
                .internal("seek reverse log")?;
            self.file
                .read_exact(&mut self.block)
                .internal("read reverse log")?;
            self.block_start = start;
            self.scanned += size;
        }
        Ok(&self.block[..(end - self.block_start) as usize])
    }

    fn previous(&mut self, cancel: &CancellationToken) -> R<Option<(u64, LogLine)>> {
        let end = self.cursor.offset;
        if end == 0 {
            return Ok(None);
        }
        let mut position = end;
        let mut reversed = Vec::new();
        let mut overflow = false;
        while position > 0 {
            if cancel.is_cancelled() {
                return Err(ObserveError::SourceUnavailable.into());
            }
            let block = self.read_before(position)?;
            // Ignore at most one terminating LF, including at a block boundary.
            let skip = usize::from(position == end && block.last() == Some(&b'\n'));
            let bytes = &block[..block.len() - skip];
            let start = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
            let piece = &bytes[start..];
            let remaining = MAX_LINE - reversed.len();
            overflow |= piece.len() > remaining;
            reversed.extend(piece.iter().rev().take(remaining).copied());
            position -= (skip + piece.len()) as u64;
            if start > 0 {
                break;
            }
        }
        reversed.reverse();
        let mut line = if matches!(self.cursor.source, LogSource::Container { .. }) {
            crate::logs::parse_snapshot(&self.cursor.source, &reversed, self.cursor.stream)
        } else {
            crate::logs::parse(&self.cursor.source, &reversed, self.cursor.stream)
        };
        if overflow {
            line.text.push_str(" [log line truncated]");
        }
        Ok(Some((position, line)))
    }
    fn head(&mut self, filter: &Filter, cancel: &CancellationToken) -> R<Option<(u64, LogLine)>> {
        // Finish a physical line straddling the boundary before returning a cursor.
        while self.cursor.offset > self.scan_floor && self.rows_left > 0 {
            let Some((start, line)) = self.previous(cancel)? else {
                return Ok(None);
            };
            self.rows_left -= 1;
            if filter.accepts(&line) {
                return Ok(Some((start, line)));
            }
            self.cursor.offset = start;
        }
        Ok(None)
    }
}

pub(crate) async fn search(
    p: SearchLogs,
    sources: Vec<ResolvedSource>,
    roots: Vec<PathBuf>,
    docker: PathBuf,
    cancel: CancellationToken,
) -> R<SearchResult> {
    validate_sources(&p.sources)?;
    if p.limit == 0 || p.limit > 256 || sources.iter().map(|s| &s.source).ne(p.sources.iter()) {
        return Err(ObserveError::InvalidInput.into());
    }
    let filter = Filter::new(if p.regex {
        LogFilter {
            regex: Some(p.query),
            ..Default::default()
        }
    } else {
        LogFilter {
            text: Some(p.query),
            ..Default::default()
        }
    })?;
    let mut inputs = vec![];
    let mut snapshots = vec![];
    for source in sources {
        match &source.source {
            LogSource::Container { id } => {
                let pinned = crate::container::pin(&docker, id, &cancel).await?;
                let temp = ContainerSource::open(&docker, &pinned, false, false, 0)?
                    .snapshot(cancel.clone())
                    .await?;
                for (i, file) in temp.iter().enumerate() {
                    inputs.push((
                        file.path().to_owned(),
                        pinned.clone(),
                        if i == 0 {
                            LogStream::Stdout
                        } else {
                            LogStream::Stderr
                        },
                    ));
                }
                snapshots.extend(temp);
            }
            _ => {
                let path = source.path.ok_or(ObserveError::InvalidInput)?;
                let path = canonical(
                    &path,
                    matches!(source.source, LogSource::File { .. }).then_some(roots.as_slice()),
                )
                .await?;
                inputs.push((path, source.source, LogStream::Stdout));
            }
        }
    }
    tokio::task::spawn_blocking(move || {
        let _snapshots = snapshots;
        if p.before
            .as_ref()
            .is_some_and(|c| c.sources.len() != inputs.len())
        {
            return Err(ObserveError::InvalidCursor.into());
        }
        let mut readers = inputs
            .into_iter()
            .enumerate()
            .map(|(i, (path, source, stream))| {
                Reverse::open(
                    path,
                    source,
                    stream,
                    p.before.as_ref().map(|c| &c.sources[i]),
                )
            })
            .collect::<R<Vec<_>>>()?;
        let mut heads = readers
            .iter_mut()
            .map(|r| r.head(&filter, &cancel))
            .collect::<R<Vec<_>>>()?;
        let mut result = SearchResult {
            items: vec![],
            next_cursor: Some(SearchCursor {
                sources: readers.iter().map(|r| r.cursor.clone()).collect(),
            }),
        };
        // Only offsets change, and those decrease. Reserve the serialized
        // envelope with the largest possible cursor and add each escaped row once.
        let mut encoded = serde_json::to_vec(&result).internal("measure log search cursor")?;
        let mut bytes = encoded.len();
        while result.items.len() < p.limit as usize {
            // A scan-budget stop must not let another source overtake unknown history.
            if readers
                .iter()
                .zip(&heads)
                .any(|(r, h)| h.is_none() && r.cursor.offset > 0)
            {
                break;
            }
            let Some(index) = heads
                .iter()
                .enumerate()
                .filter_map(|(i, h)| {
                    h.as_ref()
                        .map(|(_, line)| (crate::logs::timestamp(&line.ts), std::cmp::Reverse(i)))
                })
                .max()
                .map(|(_, i)| i.0)
            else {
                break;
            };
            let (position, mut line) = heads[index].take().expect("selected search head");
            // Keep a single escaped JSON row below the response cap. Cursor consumes
            // the entire original physical record, including an oversized line.
            let mut boundary = line.text.len().min(64 * 1024);
            while !line.text.is_char_boundary(boundary) {
                boundary -= 1;
            }
            if boundary < line.text.len() {
                line.text.truncate(boundary);
                line.text.push_str(" [log line truncated]");
            }
            encoded.clear();
            serde_json::to_writer(&mut encoded, &line).internal("measure log search row")?;
            let size = encoded.len() + usize::from(!result.items.is_empty());
            if bytes + size > PAGE_BYTES {
                if result.items.is_empty() {
                    return Err(ObserveError::LimitExceeded.into());
                }
                break; // The unconsumed head is still at its original cursor.
            }
            bytes += size;
            result.items.push(line);
            readers[index].cursor.offset = position;
            if result.items.len() == p.limit as usize {
                break;
            }
            heads[index] = readers[index].head(&filter, &cancel)?;
        }
        if readers.iter().all(|reader| reader.cursor.offset == 0) {
            result.next_cursor = None;
        } else if let Some(cursor) = &mut result.next_cursor {
            for (saved, reader) in cursor.sources.iter_mut().zip(&readers) {
                saved.offset = reader.cursor.offset;
            }
        }
        Ok(result)
    })
    .await
    .internal("join reverse log scan")?
}
