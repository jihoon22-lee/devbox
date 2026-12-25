use super::state::Services;
use devbox_protocol::{CommonError, Ctx, DispatchError, Fail, StreamOpened};
use devbox_secrets::{
    MASK_BYTES, MaskText, MaskedText, SecretsError, SecretsService,
    mask::{Known, MASK},
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::{iter::Peekable, ops::Range, str::CharIndices, sync::Arc};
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
/// `text` without colour codes and other control characters, which would hide a stored value from
/// the search, and where the characters of `found` are in what is left. Tabs and line feeds stay. A
/// sequence goes whole, as where the app shows a log.
fn plain(text: &str, found: &[Range<usize>]) -> (String, Vec<Range<usize>>) {
    const ESC: char = '\x1b';
    // Up to `last`. Another sequence may begin before.
    let skip = |rest: &mut Peekable<CharIndices>, last: fn(char) -> bool| {
        while rest
            .next_if(|(_, c)| *c != ESC)
            .is_some_and(|(_, c)| !last(c))
        {}
    };
    let mut out = String::with_capacity(text.len());
    let mut places = Vec::new();
    let mut rest = text.char_indices().peekable();
    while let Some((at, c)) = rest.next() {
        let kind = match c {
            ESC => rest.next_if(|(_, c)| *c != ESC).map(|(_, c)| c),
            // One character for ESC and another one.
            '\u{80}'..='\u{9f}' => char::from_u32(c as u32 - 0x40),
            _ => {
                if !c.is_control() || matches!(c, '\t' | '\n') {
                    let next = found.partition_point(|place| place.end <= at);
                    if found.get(next).is_some_and(|place| place.start <= at) {
                        places.push(out.len()..out.len() + c.len_utf8());
                    }
                    out.push(c);
                }
                continue;
            }
        };
        match kind {
            Some('[') => skip(&mut rest, |c| ('@'..='~').contains(&c)),
            Some(' '..='/') => skip(&mut rest, |c| !(' '..='/').contains(&c)),
            // A title, a link or the like. The ESC of its end is taken out as the next sequence.
            Some(']' | 'P' | 'X' | '^' | '_') => {
                skip(&mut rest, |c| matches!(c, '\x07' | '\u{9c}'))
            }
            _ => {}
        }
    }
    (out, places)
}
/// The plain text, masked. It is searched as it came as well: a value may have a control character
/// of its own, and a sequence may take the first character of a value with it.
fn mask_plain(known: &Known, text: &str) -> MaskedText {
    let (text, mut places) = plain(text, &known.find(text));
    places.extend(known.find(&text));
    places.sort_unstable_by_key(|place| place.start);
    let mut out = String::with_capacity(text.len());
    let (mut from, mut count) = (0, 0);
    for place in places {
        // Places that touch are one.
        if count == 0 || place.start > from {
            out.push_str(&text[from..place.start]);
            out.push_str(MASK);
            count += 1;
        }
        from = from.max(place.end);
    }
    out.push_str(&text[from..]);
    // Beside a masked place a token can have edges it did not have before.
    let more = known.mask(&out);
    MaskedText {
        text: more.text,
        count: count + more.count,
    }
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
