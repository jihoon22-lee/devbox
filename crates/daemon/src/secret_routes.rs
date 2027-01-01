use super::state::Services;
use devbox_protocol::{CommonError, Ctx, DispatchError, Fail, StreamOpened};
use devbox_secrets::{
    MASK_BYTES, MaskText, MaskedText, SecretsError, SecretsService,
    mask::{Known, MASK, Search, decoded_chars},
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::{ops::Range, sync::Arc};
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RunSecretRequest {
    pub run_id: String,
}
pub(crate) fn native(method: &str) -> bool {
    matches!(
        method,
        "secrets.key_status" | "secrets.bootstrap" | "secrets.unlock"
    )
}
pub(crate) fn internal(method: &str) -> bool {
    native(method) || method == "secrets.run"
}
fn input<T: serde::de::DeserializeOwned>(raw: &RawValue) -> Result<T, DispatchError> {
    serde_json::from_str(raw.get()).map_err(|_| {
        DispatchError::common(CommonError::InvalidParams {
            reason: "invalid secret request".into(),
        })
    })
}
fn output<T: Serialize>(method: &str, value: T) -> Result<Box<RawValue>, DispatchError> {
    serde_json::value::to_raw_value(&value)
        .map_err(|_| DispatchError::internal(method, "serialize secret response"))
}
fn error<E: Serialize>(method: &str, error: Fail<E>) -> DispatchError {
    match error {
        Fail::Domain(e) => DispatchError {
            error: devbox_protocol::to_wire(&e),
            diagnostic_id: None,
        },
        Fail::Internal(msg) => DispatchError::internal(method, &msg),
    }
}
pub(crate) async fn dispatch(
    services: Arc<Services>,
    method: &str,
    ctx: Ctx,
    raw: Box<RawValue>,
) -> Result<Box<RawValue>, DispatchError> {
    match method {
        "secrets.key_status" => {
            let _: devbox_secrets::Empty = input(&raw)?;
            output(
                method,
                services
                    .secrets
                    .status()
                    .await
                    .map_err(|e| error(method, e))?,
            )
        }
        "secrets.bootstrap" => output(
            method,
            services
                .secrets
                .bootstrap(input(&raw)?)
                .await
                .map_err(|e| error(method, e))?,
        ),
        "secrets.unlock" => {
            let key: devbox_protocol::secrets::Unlock = input(&raw)?;
            // Own and wipe the decoded JSON buffer before asynchronous key exchange.
            use zeroize::Zeroize;
            let text: Box<str> = raw.into();
            let mut text = String::from(text);
            text.zeroize();
            output(
                method,
                services
                    .secrets
                    .unlock(key)
                    .await
                    .map_err(|e| error(method, e))?,
            )
        }
        "secrets.run" => {
            let request: RunSecretRequest = input(&raw)?;
            let payload = services
                .runs
                .resolve_run_secrets(&request.run_id)
                .await
                .map_err(|e| error(method, e))?;
            let ends = ctx.open_stream().map_err(|e| {
                DispatchError::internal(method, &format!("open secret stream: {e:?}"))
            })?;
            let id = ends.id;
            tokio::spawn(async move {
                let send = async {
                    ends.tx.write(&(payload.len() as u32).to_le_bytes()).await?;
                    ends.tx.write(&payload).await
                };
                let _ = tokio::time::timeout(std::time::Duration::from_secs(10), send).await;
                ends.tx.finish().await;
            });
            output(method, StreamOpened { stream_id: id })
        }
        _ => Err(DispatchError::common(CommonError::MethodNotFound {
            method: method.into(),
        })),
    }
}
type Letter = (char, Range<usize>);
const ESC: char = '\x1b';

/// Only a complete sequence is formatting. On a bad prefix leave all following characters to the caller.
fn sequence(input: &[Letter]) -> Option<usize> {
    let (kind, mut at) = match input[0].0 {
        ESC => (input.get(1)?.0, 2),
        c @ '\u{80}'..='\u{9f}' => (char::from_u32(c as u32 - 0x40)?, 1),
        _ => return None,
    };
    match kind {
        '[' => {
            while matches!(input.get(at)?.0, '0'..='?') {
                at += 1;
            }
            while matches!(input.get(at)?.0, ' '..='/') {
                at += 1;
            }
            ('@'..='~').contains(&input.get(at)?.0).then_some(at + 1)
        }
        ' '..='/' => {
            while matches!(input.get(at)?.0, ' '..='/') {
                at += 1;
            }
            ('0'..='~').contains(&input.get(at)?.0).then_some(at + 1)
        }
        ']' | 'P' | 'X' | '^' | '_' => loop {
            match input.get(at)?.0 {
                '\x07' if kind == ']' => return Some(at + 1),
                '\u{9c}' => return Some(at + 1),
                ESC if input.get(at + 1)?.0 == '\\' => return Some(at + 2),
                c if c.is_control() => return None,
                _ => at += 1,
            }
        },
        // A lone ESC before an ordinary letter is not a command.
        '7' | '8' | '=' | '>' | 'D' | 'E' | 'H' | 'M' | 'N' | 'O' | 'Z' | '\\' | 'c' => Some(at),
        _ => None,
    }
}

/// Each byte in a search view remembers the full original character or escape that supplied it.
#[derive(Default)]
struct View {
    text: String,
    places: Vec<Range<usize>>,
}
impl View {
    fn push(&mut self, c: char, place: &Range<usize>) {
        self.text.push(c);
        self.places.resize(self.text.len(), place.clone());
    }

    fn find(&self, known: &Known, found: &mut Vec<Range<usize>>) {
        found.extend(
            known
                .find_in(&self.text, Search::Stored)
                .into_iter()
                .map(|part| self.places[part.start].start..self.places[part.end - 1].end),
        );
    }
}

fn unformatted(mut input: &[Letter], mut keep: impl FnMut(char, &Range<usize>)) {
    while let Some((c, place)) = input.first() {
        if let Some(len) = sequence(input) {
            input = &input[len..];
        } else {
            keep(*c, place);
            input = &input[1..];
        }
    }
}

/// Search the original, the text without terminal formatting (a value may itself contain a
/// control), and one reading that also joins across controls, including escaped ones.
pub(super) fn mask_plain(known: &Known, text: &str) -> MaskedText {
    let mut found = known.find_in(text, Search::Stored);
    let mut visible = View::default();
    {
        let original: Vec<_> = text
            .char_indices()
            .map(|(at, c)| (c, at..at + c.len_utf8()))
            .collect();
        let mut plain = View::default();
        unformatted(&original, |c, place| {
            plain.push(c, place);
            if !c.is_control() || matches!(c, '\t' | '\n') {
                visible.push(c, place);
            }
        });
        plain.find(known, &mut found);
    }
    let mut joined = View::default();
    unformatted(&decoded_chars(text), |c, place| {
        if !c.is_control() {
            joined.push(c, place);
        }
    });
    joined.find(known, &mut found);

    // Even a value wholly inside removed formatting needs a marker at its former position.
    for place in &mut found {
        let start = visible.places.partition_point(|p| p.end <= place.start);
        let end = visible.places.partition_point(|p| p.start < place.end);
        *place = start..end;
    }
    // Tokens start and end at visible boundaries, including tabs and line breaks.
    found.extend(known.find_in(&visible.text, Search::Both));
    found.sort_unstable_by_key(|place| place.start);
    let mut out = String::with_capacity(visible.text.len());
    let (mut from, mut count) = (0, 0);
    for Range { start, end } in found {
        if count == 0 || start > from {
            out.push_str(&visible.text[from..start]);
            out.push_str(MASK);
            count += 1;
        }
        from = from.max(end);
    }
    out.push_str(&visible.text[from..]);
    MaskedText { text: out, count }
}
/// Neither the text nor a value reaches a log or an error.
async fn masked(secrets: &SecretsService, p: MaskText) -> Result<MaskedText, Fail<SecretsError>> {
    if p.text.len() > MASK_BYTES {
        return Err(SecretsError::InvalidInput.into());
    }
    let known = secrets.known().await?;
    // A long text takes a while, which must not hold up the terminals.
    let done = tokio::task::spawn_blocking(move || mask_plain(&known, &p.text)).await;
    done.map_err(|_| Fail::Internal("mask a text".into()))
}
pub(crate) fn register(
    router: devbox_protocol::Router<Services>,
) -> devbox_protocol::Router<Services> {
    router
        .register::<devbox_secrets::Reset, _, _>(|s, _, _| async move { s.secrets.reset().await })
        .register::<devbox_secrets::Status, _, _>(|s, _, _| async move {
            s.secrets.public_status().await
        })
        .register::<devbox_secrets::List, _, _>(|s, _, _| async move { s.secrets.list().await })
        .register::<devbox_secrets::Set, _, _>(|s, _, p| async move { s.secrets.set(p).await })
        .register::<devbox_secrets::Delete, _, _>(
            |s, _, p| async move { s.secrets.delete(p).await },
        )
        .register::<devbox_secrets::ExportKey, _, _>(|s, _, _| async move {
            s.secrets.export_key().await
        })
        .register::<devbox_secrets::ImportKey, _, _>(|s, _, p| async move {
            s.secrets.import_key(p).await
        })
        .register::<devbox_secrets::SecretsMask, _, _>(|s, _, p| async move {
            masked(&s.secrets, p).await
        })
}

#[cfg(test)]
#[path = "secret_routes_tests.rs"]
mod tests;
