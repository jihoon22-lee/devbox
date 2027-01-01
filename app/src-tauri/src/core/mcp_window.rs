//! The isolated host never receives an arbitrary URL or script command.
use super::mcp_document::{HOST_URL, SANDBOX_URL, session_key, valid_message};
use serde::Deserialize;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// The WebView channel can have queued data even after a successful send.
/// An ACK is emitted by Devbox only after the main renderer has read the frame.
#[derive(Default)]
pub struct Delivery {
    sent: u32,
    received: u32,
    outstanding: VecDeque<(usize, Instant)>,
    bytes: usize,
}
impl Delivery {
    pub fn push(&mut self, now: Instant, size: usize) -> Option<u32> {
        let bytes = self.bytes.checked_add(size)?;
        if self.expired(now) || self.outstanding.len() >= 64 || bytes > 2 * 1024 * 1024 {
            return None;
        }
        self.sent = self.sent.checked_add(1)?;
        self.outstanding.push_back((size, now));
        self.bytes = bytes;
        Some(self.sent)
    }
    pub fn ack(&mut self, sequence: u32) -> bool {
        if sequence <= self.received || sequence > self.sent {
            return false;
        }
        while self.received < sequence {
            let Some((bytes, _)) = self.outstanding.pop_front() else {
                return false;
            };
            self.bytes -= bytes;
            self.received += 1;
        }
        true
    }
    pub fn expired(&self, now: Instant) -> bool {
        self.outstanding
            .front()
            .is_some_and(|(_, at)| now.saturating_duration_since(*at) >= Duration::from_secs(12))
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum WindowAction {
    Ack { sequence: u32 },
    Send { json: String },
    Resize { width: u32, height: u32 },
    Visible { show: bool },
    Close {},
}

impl WindowAction {
    pub fn valid(&self) -> bool {
        match self {
            Self::Ack { sequence } => *sequence != 0,
            Self::Send { json } => valid_message(json),
            Self::Resize { width, height } => {
                (1..=16384).contains(width) && (1..=16384).contains(height)
            }
            Self::Visible { .. } | Self::Close {} => true,
        }
    }
}

pub fn allowed(label: &str, main: usize, caller: usize, active: &str, requested: &str) -> bool {
    label == "main" && main != 0 && main == caller && active == requested && session_key(requested)
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Stage {
    #[default]
    Empty,
    Navigating,
    Served,
}

#[derive(Default, Clone, Copy)]
pub struct Policy {
    top: Stage,
    proxy: Stage,
    app: bool,
    depth: u8,
}

pub fn frame_uri(depth: u8, uri: &str) -> bool {
    matches!((depth, uri), (1, SANDBOX_URL) | (2, "about:srcdoc"))
}

impl Policy {
    pub fn created(&mut self, depth: u8) -> bool {
        if depth != self.depth + 1 || depth > 2 {
            return false;
        }
        self.depth = depth;
        true
    }

    pub fn navigate(&mut self, top: bool, url: &str) -> bool {
        match (top, url) {
            (true, HOST_URL) if self.top == Stage::Empty => self.top = Stage::Navigating,
            (false, SANDBOX_URL) if self.top == Stage::Served && self.proxy == Stage::Empty => {
                self.proxy = Stage::Navigating
            }
            (false, "about:srcdoc") if self.proxy == Stage::Served && !self.app => self.app = true,
            _ => return false,
        }
        true
    }

    pub fn resource(&mut self, url: &str, method: &str, document: bool) -> bool {
        if !document || method != "GET" {
            return false;
        }
        match url {
            HOST_URL if self.top == Stage::Navigating => self.top = Stage::Served,
            SANDBOX_URL if self.proxy == Stage::Navigating => self.proxy = Stage::Served,
            _ => return false,
        }
        true
    }

    pub fn channel(&self, current: &str, sender: &str) -> bool {
        self.top == Stage::Served
            && self.proxy == Stage::Served
            && current == HOST_URL
            && sender == HOST_URL
    }
}

#[cfg(test)]
mod tests;
