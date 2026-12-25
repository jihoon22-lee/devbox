//! `notes.insert_preview` and `notes.insert`: a picked text is shown as it would go into a note,
//! masked with the values stored now, and goes in only while that still changes nothing. Only the
//! kind of the note, counts and result codes are logged.
use super::state::Services;
use devbox_notes::{
    InsertNote, InsertPlace, InsertPreview, InsertTarget, InsertedNote, NotesError, PreviewInsert,
};
use devbox_protocol::{Fail, Internal};
use devbox_secrets::{SecretsError, mask::Known};
use std::sync::Arc;

/// The values stored now. Refused while they cannot be read: no text passes as searched.
pub(super) async fn known(s: &Services) -> Result<Known, Fail<NotesError>> {
    s.secrets.known().await.map_err(|error| match error {
        Fail::Domain(SecretsError::Locked | SecretsError::KeyMismatch) => {
            NotesError::SecretsLocked.into()
        }
        Fail::Domain(_) => Fail::Internal("read stored secrets".into()),
        Fail::Internal(error) => Fail::Internal(error),
    })
}

/// A sanitized filename may join fragments of a value. Never echo any part of
/// the rejected title, including in the error detail.
fn check_name(known: &Known, title: &str, path: &str) -> Result<(), NotesError> {
    let file = path.rsplit('/').next().unwrap_or(path);
    if [title, title.trim(), file, path]
        .iter()
        .any(|value| !known.find(value).is_empty())
    {
        return Err(NotesError::InsertTitleHasSecret);
    }
    Ok(())
}

pub(super) async fn preview(
    s: Arc<Services>,
    p: PreviewInsert,
) -> Result<InsertPreview, Fail<NotesError>> {
    let known = known(&s).await?;
    let vault = s.notes.insert_vault().await?;
    let (path, rev) = s.notes.insert_target(&p.place).await?;
    if vault != s.notes.insert_vault().await? {
        return Err(NotesError::InsertVaultChanged.into());
    }
    if let InsertPlace::New { title, .. } = &p.place {
        check_name(&known, title, &path)?;
    }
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
    tracing::info!(masked, "note insert previewed");
    Ok(InsertPreview {
        vault,
        text,
        masked,
        path,
        rev,
    })
}

/// A text that would be masked now is refused and not masked: the user saw another one.
async fn nothing_to_mask(
    s: Arc<Services>,
    text: String,
    title: Option<String>,
    path: String,
) -> Result<(), Fail<NotesError>> {
    let known = known(&s).await?;
    if let Some(title) = title {
        check_name(&known, &title, &path)?;
    }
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
    let kind = p.target.kind();
    let bytes = p.text.len();
    let title = match &p.target {
        InsertTarget::New { title, .. } => Some(title.clone()),
        InsertTarget::Existing { .. } => None,
    };
    let text = p.text.clone();
    let services = s.clone();
    let allowed = move |path| nothing_to_mask(services.clone(), text.clone(), title.clone(), path);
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
