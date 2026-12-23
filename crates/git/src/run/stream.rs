//! Bounded Git stdout with the same process lifetime for captured bytes and streamed hashes.
use super::*;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncWriteExt};

pub(crate) async fn execute_bytes(
    command: Command,
    timeout: Duration,
    input: Option<&[u8]>,
    cap: usize,
) -> Result<(i32, Vec<u8>, Vec<u8>), GitError> {
    let mut out = Vec::new();
    let (code, err) = execute_into(command, timeout, input, cap, |chunk| {
        out.extend_from_slice(chunk)
    })
    .await?;
    Ok((code, out, err))
}

// Diff and index bytes never cross the RPC boundary or need a contiguous allocation.
// Limit work on generated files separately from the display and per-patch limit.
const MAX_HASH_BYTES: usize = 128 * 1024 * 1024;
pub(crate) async fn git_hash(dir: &Path, args: &[&str]) -> Result<Sha256, GitError> {
    let mut hash = Sha256::new();
    let (code, err) = execute_into(command(dir, args), TIMEOUT, None, MAX_HASH_BYTES, |chunk| {
        hash.update(chunk)
    })
    .await?;
    if code != 0 {
        return Err(failure(args, &String::from_utf8_lossy(&err)));
    }
    Ok(hash)
}

pub(crate) async fn hash_reader(mut file: impl AsyncRead + Unpin) -> Result<String, GitError> {
    let mut hash = Sha256::new();
    read_chunks(&mut file, MAX_HASH_BYTES, |chunk| hash.update(chunk)).await?;
    Ok(format!("{:x}", hash.finalize()))
}

async fn read_chunks(
    reader: &mut (impl AsyncRead + Unpin),
    cap: usize,
    mut consume: impl FnMut(&[u8]),
) -> Result<(), GitError> {
    let mut remaining = cap;
    let mut buf = vec![0u8; 32 * 1024];
    loop {
        let n = reader
            .read(&mut buf)
            .await
            .map_err(|err| internal(err, "read Git data"))?;
        if n == 0 {
            return Ok(());
        }
        remaining = remaining.checked_sub(n).ok_or(GitError::LimitExceeded)?;
        consume(&buf[..n]);
    }
}
/// Reads at most `cap` bytes of stdout and [`MAX_OUTPUT`] of stderr; either limit stops reading.
async fn execute_into(
    mut command: Command,
    timeout: Duration,
    input: Option<&[u8]>,
    cap: usize,
    mut consume: impl FnMut(&[u8]),
) -> Result<(i32, Vec<u8>), GitError> {
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command.spawn().map_err(|error| {
        tracing::error!(%error, "spawn Git command");
        GitError::Internal
    })?;
    #[cfg(unix)]
    let _owned_group = OwnedGroup(child.id().ok_or(GitError::Internal)?);
    let mut stdout = child
        .stdout
        .take()
        .ok_or(GitError::Internal)?
        .take(cap.saturating_add(1) as u64);
    let mut stderr = child
        .stderr
        .take()
        .ok_or(GitError::Internal)?
        .take((MAX_OUTPUT + 1) as u64);
    let mut stdin = child.stdin.take();
    let mut err = Vec::new();
    let read = async {
        tokio::try_join!(
            read_chunks(&mut stdout, cap, &mut consume),
            read_bounded(&mut stderr, &mut err, MAX_OUTPUT),
            async {
                if let (Some(stdin), Some(input)) = (stdin.as_mut(), input) {
                    stdin
                        .write_all(input)
                        .await
                        .map_err(|e| internal(e, "write Git input"))?;
                    stdin
                        .shutdown()
                        .await
                        .map_err(|e| internal(e, "close Git input"))?;
                }
                drop(stdin.take());
                Ok::<(), GitError>(())
            }
        )?;
        let status = child
            .wait()
            .await
            .map_err(|error| internal(error, "wait Git command"))?;
        Ok(status.code().unwrap_or(-1))
    };
    let result = tokio::time::timeout(timeout, read)
        .await
        .map_err(|_| GitError::TimedOut)
        .and_then(|result| result);
    let code = match result {
        Ok(code) => code,
        Err(error) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(error);
        }
    };
    Ok((code, err))
}
/// Max bytes for a single NUL-delimited Git record; well above `PATH_MAX` + stage metadata while
/// keeping streaming memory bounded even on corrupt or non-NUL output.
const MAX_RECORD_BYTES: usize = 256 * 1024;
/// The NUL record reader for a prepared command. `args` only name the operation in a failure.
pub(crate) async fn nul_records<T, F>(
    mut command: Command,
    args: &[&str],
    mut remaining: usize,
    mut on_entry: F,
) -> Result<Option<T>, GitError>
where
    F: FnMut(&[u8]) -> Result<std::ops::ControlFlow<T>, GitError>,
{
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command.spawn().map_err(|error| {
        tracing::error!(%error, "spawn Git command");
        GitError::Internal
    })?;
    #[cfg(unix)]
    let _owned_group = OwnedGroup(child.id().ok_or(GitError::Internal)?);
    let mut stdout = child.stdout.take().ok_or(GitError::Internal)?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or(GitError::Internal)?
        .take((MAX_OUTPUT + 1) as u64);
    let mut err = Vec::new();
    let stream = async {
        let read_stdout = async {
            let mut chunk = vec![0_u8; 64 * 1024];
            let mut record = Vec::new();
            loop {
                let n = stdout
                    .read(&mut chunk)
                    .await
                    .map_err(|error| internal(error, "read Git output"))?;
                if n == 0 {
                    if !record.is_empty()
                        && let std::ops::ControlFlow::Break(value) = on_entry(&record)?
                    {
                        return Ok(Some(value));
                    }
                    return Ok(None);
                }
                remaining = remaining.checked_sub(n).ok_or(GitError::LimitExceeded)?;
                let mut slice = &chunk[..n];
                while let Some(pos) = slice.iter().position(|byte| *byte == 0) {
                    if record.len().saturating_add(pos) > MAX_RECORD_BYTES {
                        return Err(GitError::LimitExceeded);
                    }
                    let entry = if record.is_empty() {
                        &slice[..pos]
                    } else {
                        record.extend_from_slice(&slice[..pos]);
                        &record[..]
                    };
                    if !entry.is_empty()
                        && let std::ops::ControlFlow::Break(value) = on_entry(entry)?
                    {
                        return Ok(Some(value));
                    }
                    record.clear();
                    slice = &slice[pos + 1..];
                }
                if !slice.is_empty() {
                    if record.len().saturating_add(slice.len()) > MAX_RECORD_BYTES {
                        return Err(GitError::LimitExceeded);
                    }
                    record.extend_from_slice(slice);
                }
            }
        };
        let early = {
            let read_stderr = read_bounded(&mut stderr, &mut err, MAX_OUTPUT);
            tokio::pin!(read_stdout);
            tokio::pin!(read_stderr);
            let mut stderr_done = false;
            let early = loop {
                tokio::select! {
                    res = &mut read_stdout => break res?,
                    res = &mut read_stderr, if !stderr_done => {
                        res?;
                        stderr_done = true;
                    }
                }
            };
            if early.is_none() && !stderr_done {
                read_stderr.await?;
            }
            early
        };
        if let Some(value) = early {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Ok(Some(value));
        }
        let status = child
            .wait()
            .await
            .map_err(|error| internal(error, "wait Git command"))?;
        if status.success() {
            Ok(None)
        } else {
            Err(failure(args, &String::from_utf8_lossy(&err)))
        }
    };
    match tokio::time::timeout(TIMEOUT, stream).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            Err(error)
        }
        Err(_) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            Err(GitError::TimedOut)
        }
    }
}
