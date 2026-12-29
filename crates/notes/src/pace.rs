//! The processor time one rendering may take, and the sanitizer kept within it: it stops
//! being fed, and its result being written, once that time is used up.

use crate::render::OverBudget;
use rustix::time::{ClockId, clock_gettime};
use std::io::{self, Read, Write};
use std::time::Duration;

/// Time of the rendering thread's own, so that a busy machine does not refuse a note.
pub(crate) const RENDER_TIME: Duration = Duration::from_secs(5);
/// The parsers are fed at most this much between two looks at the clock.
pub(crate) const PIECE: usize = 4096;

fn thread_time() -> Duration {
    let time = clock_gettime(ClockId::ThreadCPUTime);
    Duration::new(
        u64::try_from(time.tv_sec).unwrap_or_default(),
        u32::try_from(time.tv_nsec).unwrap_or_default(),
    )
}

/// The thread time at which a rendering is given up.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Until(Duration);

impl Until {
    pub(crate) fn within(time: Duration) -> Self {
        Self(thread_time().saturating_add(time))
    }

    /// A render may resume on a different blocking worker after image I/O.
    /// Only the unused CPU time travels across the await.
    pub(crate) fn remaining(self) -> Result<Duration, OverBudget> {
        self.0
            .checked_sub(thread_time())
            .filter(|time| !time.is_zero())
            .ok_or(OverBudget)
    }

    pub(crate) fn check(self) -> Result<(), OverBudget> {
        if thread_time() < self.0 {
            Ok(())
        } else {
            Err(OverBudget)
        }
    }

    /// `items` for as long as time is left, looked at every so often. What comes of them
    /// may be cut short, so the caller looks at the time again before it uses that.
    pub(crate) fn paced<T>(self, items: impl Iterator<Item = T>) -> impl Iterator<Item = T> {
        let mut seen = 0_u32;
        items.take_while(move |_| {
            seen = seen.wrapping_add(1);
            !seen.is_multiple_of(1024) || self.check().is_ok()
        })
    }
}

/// `text` cut into pieces of about `size` bytes, between characters.
pub(crate) fn pieces(mut text: &str, size: usize) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        let mut end = size.min(text.len());
        while !text.is_char_boundary(end) {
            end += 1;
        }
        let (piece, rest) = text.split_at(end);
        text = rest;
        (!piece.is_empty()).then_some(piece)
    })
}

struct Paced<'a> {
    rest: &'a [u8],
    until: Until,
}

impl Read for Paced<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.until.check().map_err(|_| io::ErrorKind::TimedOut)?;
        let length = out.len().min(PIECE);
        self.rest.read(&mut out[..length])
    }
}

struct Capped {
    out: Vec<u8>,
    max: usize,
    until: Until,
    writes: usize,
}

impl Write for Capped {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // The serializer writes in small parts: not every one needs the clock.
        if self.writes.is_multiple_of(64) {
            self.until.check().map_err(|_| io::ErrorKind::TimedOut)?;
        }
        self.writes += 1;
        if self.out.len() + bytes.len() > self.max {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.out.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn read(
    builder: &ammonia::Builder,
    html: &str,
    until: Until,
) -> Result<ammonia::Document, OverBudget> {
    let paced = Paced {
        rest: html.as_bytes(),
        until,
    };
    builder.clean_from_reader(paced).map_err(|_| OverBudget)
}

fn write(document: &ammonia::Document, max: usize, until: Until) -> Result<String, OverBudget> {
    let mut capped = Capped {
        out: Vec::new(),
        max,
        until,
        writes: 0,
    };
    document.write_to(&mut capped).map_err(|_| OverBudget)?;
    String::from_utf8(capped.out).map_err(|_| OverBudget)
}

/// `builder.clean(html)`, or [`OverBudget`] when `until` passes or the result grows past
/// `max` bytes.
pub(crate) fn sanitize(
    builder: &ammonia::Builder,
    html: &str,
    max: usize,
    until: Until,
) -> Result<String, OverBudget> {
    write(&read(builder, html, until)?, max, until)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_used_up_stops_each_stage() {
        let (spent, ample) = (Until::within(Duration::ZERO), Until::within(RENDER_TIME));
        assert!(spent.remaining().is_err());
        assert!(ample.remaining().expect("time left") <= RENDER_TIME);
        let builder = ammonia::Builder::default();
        assert!(crate::nesting::check("<p>x</p>", spent).is_err());
        assert!(read(&builder, "<p>x</p>", spent).is_err());
        let document = read(&builder, "<p>x</p>", ample).expect("read");
        assert!(write(&document, 100, spent).is_err());
        assert_eq!(write(&document, 100, ample).as_deref(), Ok("<p>x</p>"));
        assert!(write(&document, 3, ample).is_err());
    }

    #[test]
    fn a_time_used_up_cuts_the_events_short() {
        assert_eq!(Until::within(Duration::ZERO).paced(0..5_000).count(), 1_023);
        assert_eq!(Until::within(RENDER_TIME).paced(0..5_000).count(), 5_000);
    }

    #[test]
    fn pieces_end_between_characters() {
        assert_eq!(pieces("a가b", 2).collect::<Vec<_>>(), ["a가", "b"]);
        assert_eq!(pieces("", 2).count(), 0);
    }
}
