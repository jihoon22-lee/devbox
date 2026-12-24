//! `notes.insert_preview` and `notes.insert`: a picked text is shown as it would go into a note,
//! masked with the values stored now, and goes in only while that still changes nothing. Only the
//! kind of the note, counts and result codes are logged.
use super::state::Services;
use devbox_notes::{
    InsertNote, InsertPreview, InsertTarget, InsertedNote, NotesError, PreviewInsert,
};
use devbox_protocol::{Fail, Internal};
use devbox_secrets::{SecretsError, mask::Known};
use std::sync::Arc;

async fn known(s: &Services) -> Result<Known, Fail<NotesError>> {
    s.secrets.known().await.map_err(|error| match error {
        Fail::Domain(SecretsError::Locked | SecretsError::KeyMismatch) => {
            NotesError::SecretsLocked.into()
        }
        Fail::Domain(_) => Fail::Internal("read stored secrets".into()),
        Fail::Internal(error) => Fail::Internal(error),
    })
}

pub(super) async fn preview(
    s: Arc<Services>,
    p: PreviewInsert,
) -> Result<InsertPreview, Fail<NotesError>> {
    let known = known(&s).await?;
    let at = s.notes.now_minute();
    let (text, sources) = (p.text, p.sources);
    // Searching long texts takes a while, which must not hold up the terminals.
    let (text, masked) = tokio::task::spawn_blocking(move || {
        devbox_notes::compose(&text, &sources, &at, |text| {
            let masked = known.mask(text);
            (masked.text, masked.count)
        })
    })
    .await
    .internal("join note insert preview")??;
    let (path, rev) = s.notes.insert_target(&p.place).await?;
    tracing::info!(masked, "note insert previewed");
    Ok(InsertPreview {
        text,
        masked,
        path,
        rev,
    })
}

/// A text that would be masked now is refused and not masked: the user saw another one.
async fn nothing_to_mask(s: Arc<Services>, text: String) -> Result<(), Fail<NotesError>> {
    let known = known(&s).await?;
    let same = tokio::task::spawn_blocking(move || known.mask(&text).text == text)
        .await
        .internal("join note insert check")?;
    match same {
        true => Ok(()),
        false => Err(NotesError::InsertHasSecret.into()),
    }
}

pub(super) async fn insert(
    s: Arc<Services>,
    p: InsertNote,
) -> Result<InsertedNote, Fail<NotesError>> {
    let kind = match p.target {
        InsertTarget::Existing { .. } => "existing",
        InsertTarget::New { .. } => "new",
    };
    let bytes = p.text.len();
    let allowed = nothing_to_mask(s.clone(), p.text.clone());
    let result = s.notes.insert(p, allowed).await;
    // A domain error displays its code and nothing else.
    let code = match &result {
        Ok(_) => "ok".to_owned(),
        Err(Fail::Domain(error)) => error.to_string(),
        Err(Fail::Internal(_)) => "internal".to_owned(),
    };
    tracing::info!(kind, code, bytes, "note insert");
    result
}
