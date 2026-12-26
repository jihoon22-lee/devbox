//! A pending switch identifies a particular start, even after another turn in that file.
use super::*;
use std::fs::File;

pub(crate) fn latest(root: &Path, workdir: &str, binding: &Binding) -> Result<Binding, Diagnostic> {
    if binding.rollout.is_none() || binding.thread_id.is_none() || binding.turn_id.is_none() {
        return Err(Diagnostic::Invalid);
    }
    let latest = find(root, workdir, binding, Need::Switch, &mut 0)?;
    if !binding
        .rollout_stamp
        .as_ref()
        .zip(latest.rollout_stamp.as_ref())
        .is_some_and(|(a, b)| a.file.matches(&b.file))
    {
        return Err(Diagnostic::Invalid);
    }
    Ok(latest)
}

impl Need {
    // Read one bounded line on the same handle as session_meta and the tail.
    // The original start may already be outside the tail window.
    pub(super) fn check_report(
        self,
        file: &mut File,
        first: u64,
        binding: &Binding,
    ) -> Result<(), Diagnostic> {
        if self != Self::Switch {
            return Ok(());
        }
        let offset = binding
            .turn_offset
            .filter(|&n| n >= first)
            .ok_or(Diagnostic::Invalid)?;
        file.seek(SeekFrom::Start(offset - 1))
            .map_err(|_| Diagnostic::Unavailable)?;
        let mut prev = [0];
        file.read_exact(&mut prev)
            .map_err(|_| Diagnostic::Unavailable)?;
        let mut line = Vec::new();
        BufReader::new(file.take(MAX_LINE_BYTES as u64))
            .read_until(b'\n', &mut line)
            .map_err(|_| Diagnostic::Unavailable)?;
        if prev[0] != b'\n' || line.last() != Some(&b'\n') {
            return Err(Diagnostic::Invalid);
        }
        let record: Record = serde_json::from_slice(&line).map_err(|_| Diagnostic::Invalid)?;
        let event: Lifecycle =
            serde_json::from_str(record.payload.get()).map_err(|_| Diagnostic::Invalid)?;
        if record.kind != "event_msg"
            || event.kind != "task_started"
            || event.turn_id != binding.turn_id
            || record.timestamp.as_deref().and_then(utc_ms) != binding.turn_started_ms
        {
            return Err(Diagnostic::Invalid);
        }
        Ok(())
    }

    pub(super) fn accepts_start(
        self,
        binding: &Binding,
        stamp: &Stamp,
        offset: u64,
        at: i64,
    ) -> bool {
        if self == Self::Switch {
            // A start appended after the verified report supersedes approval even if the clock went back.
            binding
                .turn_offset
                .is_some_and(|original| offset >= original)
        } else {
            at >= binding.launch_ms || binding.appended_since_send(stamp, offset)
        }
    }
}
