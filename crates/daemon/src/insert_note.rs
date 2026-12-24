//! `notes.insert_preview`: the picked text as it would go into a note, masked with the values
//! stored now. Nothing is written, and only counts are logged.
use super::state::Services;
use devbox_notes::{InsertPreview, NotesError, PreviewInsert};
use devbox_protocol::{Fail, Internal};
use devbox_secrets::SecretsError;
use std::sync::Arc;

pub(super) async fn preview(
    s: Arc<Services>,
    p: PreviewInsert,
) -> Result<InsertPreview, Fail<NotesError>> {
    let known = s.secrets.known().await.map_err(|error| match error {
        Fail::Domain(SecretsError::Locked | SecretsError::KeyMismatch) => {
            NotesError::SecretsLocked.into()
        }
        Fail::Domain(_) => Fail::Internal("read stored secrets".into()),
        Fail::Internal(error) => Fail::Internal(error),
    })?;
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
