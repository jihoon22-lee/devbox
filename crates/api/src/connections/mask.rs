//! Check sensitive routing values without rewriting them. Redact only display text,
//! before either persistence or publication, with the daemon's normal text filter.
use super::*;
use devbox_secrets::{
    MaskedText,
    mask::{Known, Search},
};

pub type Scrub = fn(&Known, &str) -> MaskedText;
type Checked<T> = Result<T, ExternalFault>;

#[derive(Clone)]
pub(super) struct Filter {
    values: Arc<Known>,
    scrub: Scrub,
}

impl Connections {
    pub(super) async fn filter(&self) -> R<Filter> {
        let known = self
            .secrets
            .known()
            .await
            .map_err(|_| ExternalFault::Secrets)?;
        Ok(Filter {
            values: Arc::new(known),
            scrub: self.mask,
        })
    }
}

impl Filter {
    pub(super) async fn work<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Self) -> Checked<T> + Send + 'static,
    ) -> Checked<T> {
        let filter = self.clone();
        tokio::task::spawn_blocking(move || f(&filter))
            .await
            .map_err(|_| ExternalFault::Unavailable)?
    }

    fn mask(&self, text: &str) -> MaskedText {
        (self.scrub)(&self.values, text)
    }

    pub(super) fn has_token(&self, raw: &[u8]) -> bool {
        // If the referenced secret rotated between loading the filter and authorization,
        // the old filter may not be able to hide it when a peer echoes credentials.
        let Ok(text) = std::str::from_utf8(raw) else {
            return false;
        };
        self.values
            .find_in(text, Search::Stored)
            .into_iter()
            .any(|range| range == (0..text.len()))
    }

    pub(super) fn literal(&self, text: &str) -> Checked<()> {
        if text.chars().any(char::is_control) || self.mask(text).text != text {
            return Err(ExternalFault::Secrets);
        }
        Ok(())
    }

    pub(super) fn config(&self, c: &ConnectionConfig) -> Checked<()> {
        self.literal(&c.name)?;
        self.literal(&c.endpoint)?;
        if let Some(card) = &c.card_url {
            self.literal(card)?;
        }
        if let Some(name) = &c.secret_ref {
            self.literal(name)?;
        }
        Ok(())
    }

    pub(super) fn info(&self, mut info: ConnectionInfo) -> Checked<ConnectionInfo> {
        if info.name.len() > 256
            || info.description.len() > 4096
            || info.skills.len() > 64
            || info.skills.iter().any(|s| s.len() > 256)
        {
            return Err(ExternalFault::TooLarge);
        }
        info.name = self.mask(&info.name).text;
        info.description = self.mask(&info.description).text;
        for skill in &mut info.skills {
            *skill = self.mask(skill).text;
        }
        Ok(info)
    }

    pub(super) fn page(&self, mut page: RemotePage) -> Checked<RemotePage> {
        if page.tasks.len() > 100 || page.next.as_ref().is_some_and(|p| p.len() > 4096) {
            return Err(ExternalFault::TooLarge);
        }
        if let Some(next) = &page.next {
            self.literal(next)?;
        }
        for item in &mut page.tasks {
            self.literal(&item.id)?;
            if let Some(context) = &item.context_id {
                self.literal(context)?;
            }
            item.label = self.mask(&item.label).text;
        }
        Ok(page)
    }

    pub(super) fn input(&self, input: &mut ExternalInput) -> Checked<u32> {
        let mut count = 0;
        if input.message.len() > 64 * 1024
            || input.answers.len() > 32
            || input
                .answers
                .iter()
                .map(|a| a.payload.as_deref().unwrap_or_default().len() + a.id.len())
                .sum::<usize>()
                > 64 * 1024
        {
            return Err(ExternalFault::TooLarge);
        }
        let message = self.mask(&input.message);
        input.message = message.text;
        count += message.count;
        for answer in &mut input.answers {
            self.literal(&answer.id)?;
            if let Some(payload) = &mut answer.payload {
                let mut json =
                    parse_json(payload.as_bytes()).map_err(|_| ExternalFault::Invalid)?;
                self.nested(&mut json, &mut count)?;
                *payload = serde_json::to_string(&json).map_err(|_| ExternalFault::Invalid)?;
                if self.mask(payload).text != *payload {
                    return Err(ExternalFault::Secrets);
                }
            }
        }
        Ok(count)
    }

    fn nested(&self, value: &mut serde_json::Value, count: &mut u32) -> Checked<()> {
        use serde_json::Value;
        match value {
            Value::String(text) => {
                let clean = self.mask(text);
                *count += clean.count;
                *text = clean.text;
            }
            Value::Array(values) => {
                for entry in values {
                    self.nested(entry, count)?;
                }
            }
            Value::Object(entries) => {
                for (key, v) in entries {
                    self.literal(key)?;
                    self.nested(v, count)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn snapshot(&self, mut snapshot: ExternalSnapshot) -> Checked<ExternalSnapshot> {
        for id in [
            &snapshot.status_id,
            &snapshot.remote_id,
            &snapshot.context_id,
            &snapshot.thread_id,
            &snapshot.run_id,
        ]
        .into_iter()
        .flatten()
        {
            if !valid_id(id) {
                return Err(ExternalFault::Protocol);
            }
            self.literal(id)?;
        }
        if snapshot.events.len() > 256
            || snapshot.artifacts.len() > 64
            || snapshot.interrupts.len() > 32
        {
            return Err(ExternalFault::TooLarge);
        }
        for event in &mut snapshot.events {
            if let Some(id) = &event.id {
                self.literal(id)?;
            }
            if let Some(name) = &mut event.name {
                *name = self.mask(name).text;
            }
            event.text = self.mask(&event.text).text;
        }
        for item in &mut snapshot.artifacts {
            item.name = self.mask(&item.name).text;
            item.mime = self.mask(&item.mime).text;
            item.text = self.mask(&item.text).text;
        }
        for item in &mut snapshot.interrupts {
            self.literal(&item.id)?;
            if let Some(expiry) = &item.expires_at {
                self.literal(expiry)?;
            }
            item.reason = self.mask(&item.reason).text;
            item.detail = self.mask(&item.detail).text;
        }
        if serde_json::to_vec(&snapshot)
            .map_err(|_| ExternalFault::Protocol)?
            .len()
            > if snapshot.state == ExternalState::Working {
                MAX_SNAPSHOT - 64
            } else {
                MAX_SNAPSHOT
            }
        {
            // A pending row must still fit after a crash changes its state to Disconnected.
            return Err(ExternalFault::TooLarge);
        }
        Ok(snapshot)
    }
}
