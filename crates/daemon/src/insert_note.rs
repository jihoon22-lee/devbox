//! `notes.insert_preview` and `notes.insert`: a picked text is shown as it would go into a note,
//! masked with the values stored now, and goes in only while that still changes nothing. Only the
//! kind of the note, counts and result codes are logged.
use super::state::Services;
use devbox_notes::{
    InsertCandidate, InsertNote, InsertPlace, InsertPreview, InsertTarget, InsertedNote,
    NotesError, PreviewInsert,
};
use devbox_protocol::{Fail, Internal};
use devbox_secrets::{SecretsError, mask::Known};
use std::sync::Arc;

/// The values stored now. Refused while they cannot be read: no text passes as searched.
pub(super) async fn known(s: &Services) -> Result<Known, Fail<NotesError>> {
    s.secrets
        .known()
        .await
        .map(Known::with_cut_titles)
        .map_err(|error| match error {
            Fail::Domain(SecretsError::Locked | SecretsError::KeyMismatch) => {
                NotesError::SecretsLocked.into()
            }
            Fail::Domain(_) => Fail::Internal("read stored secrets".into()),
            Fail::Internal(error) => Fail::Internal(error),
        })
}

/// Sanitizing a filename, rendering a template or decoding a title may join fragments of a value.
fn check_new_note(
    known: &Known,
    title: &str,
    template: Option<&str>,
    candidate: &InsertCandidate,
) -> Result<(), NotesError> {
    let path = candidate.path.as_str();
    let file = path.rsplit('/').next().unwrap_or(path);
    let displayed = candidate.display_title();
    if [
        title,
        title.trim(),
        file,
        path,
        &candidate.start,
        &displayed,
    ]
    .into_iter()
    .chain(template)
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
    let (candidate, rev) = s.notes.insert_target(&p.place).await?;
    if vault != s.notes.insert_vault().await? {
        return Err(NotesError::InsertVaultChanged.into());
    }
    let at = s.notes.now_minute();
    let (text, sources) = (p.text, p.sources);
    // Searching long texts takes a while, which must not hold up the terminals.
    let (path, text, masked) = tokio::task::spawn_blocking(move || {
        if let InsertPlace::New {
            title, template, ..
        } = &p.place
        {
            check_new_note(&known, title, template.as_deref(), &candidate)?;
        }
        let (text, masked) = devbox_notes::compose(&text, &sources, &at, |text| {
            let masked = known.mask(text);
            (masked.text, masked.count)
        })?;
        Ok::<_, NotesError>((candidate.path, text, masked))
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
    new_note: Option<(String, Option<String>)>,
    candidate: InsertCandidate,
) -> Result<(), Fail<NotesError>> {
    let known = known(&s).await?;
    tokio::task::spawn_blocking(move || {
        if let Some((title, template)) = new_note {
            check_new_note(&known, &title, template.as_deref(), &candidate)?;
        }
        if known.mask(&text).text != text {
            return Err(NotesError::InsertHasSecret.into());
        }
        Ok(())
    })
    .await
    .internal("join note insert check")?
}

pub(super) async fn insert(
    s: Arc<Services>,
    p: InsertNote,
) -> Result<InsertedNote, Fail<NotesError>> {
    let kind = p.target.kind();
    let bytes = p.text.len();
    let new_note = match &p.target {
        InsertTarget::New {
            title, template, ..
        } => Some((title.clone(), template.clone())),
        InsertTarget::Existing { .. } => None,
    };
    let text = p.text.clone();
    let services = s.clone();
    let allowed = move |candidate| {
        nothing_to_mask(services.clone(), text.clone(), new_note.clone(), candidate)
    };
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
