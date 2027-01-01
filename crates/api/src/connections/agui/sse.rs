//! The AG-UI HTTP binding consumes only SSE data fields. Event names,
//! reconnect IDs and retry hints have no meaning for a single exchange.
use super::{Checked, ExternalFault};

#[derive(Default)]
pub(super) struct Frames {
    line: Vec<u8>,
    data: Option<String>,
    started: bool,
    after_cr: bool,
}

fn data_field(line: &str) -> Option<&str> {
    let (key, value) = line.split_once(':').unwrap_or((line, ""));
    (key == "data").then(|| value.strip_prefix(' ').unwrap_or(value))
}

impl Frames {
    // The enclosing HTTP byte budget also bounds the longest line, comments
    // included, and the joined event (each inserted LF replaces a delimiter).
    pub(super) fn feed(
        &mut self,
        bytes: &[u8],
        mut emit: impl FnMut(&str) -> Checked<()>,
    ) -> Checked<()> {
        for &byte in bytes {
            if std::mem::take(&mut self.after_cr) && byte == b'\n' {
                continue;
            }
            if !matches!(byte, b'\r' | b'\n') {
                self.line.push(byte);
                continue;
            }
            self.after_cr = byte == b'\r';
            // A line boundary cannot split a UTF-8 code point. Deferring
            // decoding until here also handles a BOM split across chunks.
            let mut line = std::str::from_utf8(&self.line).map_err(|_| ExternalFault::Protocol)?;
            if !self.started {
                self.started = true;
                line = line.strip_prefix('\u{feff}').unwrap_or(line);
            }
            if line.is_empty() {
                if let Some(data) = self.data.take() {
                    emit(&data)?;
                }
            } else if let Some(value) = data_field(line) {
                if let Some(data) = &mut self.data {
                    data.push('\n');
                    data.push_str(value);
                } else {
                    self.data = Some(value.to_owned());
                }
            }
            self.line.clear();
        }
        Ok(())
    }

    // EOF must never flush pending data. Even a complete RUN_FINISHED may be
    // followed by a truncated RUN_ERROR, so check the tail before committing.
    pub(super) fn check_eof(&self) -> Checked<()> {
        let line = std::str::from_utf8(&self.line).map_err(|error| {
            if error.error_len().is_some() {
                ExternalFault::Protocol
            } else {
                ExternalFault::Disconnected
            }
        })?;
        if self.data.is_some() || data_field(line).is_some() {
            return Err(ExternalFault::Disconnected);
        }
        Ok(())
    }
}
