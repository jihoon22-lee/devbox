use super::state::Services;
use devbox_activity as activity;
use devbox_documents as documents;
use devbox_documents::{Claimed, DocumentsError};
use devbox_notes as notes;
use devbox_protocol::{Fail, Router};
use devbox_search as search;

/// Claim and take bind their lease to the requesting channel, so `server.rs`
/// dispatches them with the channel token instead of through mutation dedupe.
pub(super) fn channel_scoped(method: &str) -> bool {
    matches!(method, "documents.claim" | "documents.take")
}

/// `None` means the owner token was already cancelled and no lease was inserted;
/// staying pending lets `Router::dispatch` answer `cancelled` from that token.
async fn leased(
    result: Result<Option<Claimed>, Fail<DocumentsError>>,
) -> Result<Claimed, Fail<DocumentsError>> {
    match result? {
        Some(claimed) => Ok(claimed),
        None => std::future::pending().await,
    }
}

/// `[notes]` did not load: there is no vault, and no default one is assumed.
fn notes_on(s: &Services) -> Result<(), Fail<notes::NotesError>> {
    match s.startup.disabled.notes {
        true => Err(notes::NotesError::Disabled.into()),
        false => Ok(()),
    }
}

/// `[search]` did not load.
fn search_on(s: &Services) -> Result<(), Fail<search::SearchError>> {
    match s.startup.disabled.search {
        true => Err(search::SearchError::Disabled.into()),
        false => Ok(()),
    }
}

pub(super) fn register(router: Router<Services>) -> Router<Services> {
    router
        .register::<documents::DocumentsClaim, _, _>(|s, ctx, p| async move {
            leased(s.documents.claim(ctx.cancel, p).await).await
        })
        .register::<documents::DocumentsTake, _, _>(|s, ctx, p| async move {
            leased(s.documents.take(ctx.cancel, p).await).await
        })
        .register::<documents::DocumentsRenew, _, _>(
            |s, _, p| async move { s.documents.renew(p).await },
        )
        .register::<documents::DocumentsRelease, _, _>(|s, _, p| async move {
            s.documents.release(p).await
        })
        .register::<documents::DocumentsSave, _, _>(
            |s, _, p| async move { s.documents.save(p).await },
        )
        .register::<documents::DocumentsRead, _, _>(
            |s, _, p| async move { s.documents.read(p).await },
        )
        .register::<documents::DocumentsJournal, _, _>(|s, _, p| async move {
            s.documents.journal(p).await
        })
        .register::<documents::DocumentsJournalDrop, _, _>(|s, _, p| async move {
            s.documents.journal_drop(p).await
        })
        .register::<documents::DocumentsJournalRead, _, _>(|s, _, p| async move {
            s.documents.journal_read(p).await
        })
        .register::<documents::DocumentsRename, _, _>(|s, _, p| async move {
            s.documents.rename(p).await
        })
        .register::<notes::NotesRead, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.read(p).await
        })
        .register::<notes::NotesDatabaseView, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.database_view(p).await
        })
        .register::<notes::NotesRow, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.row(p).await
        })
        .register::<notes::NotesRowUpdate, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.row_update(p).await
        })
        .register::<notes::NotesDatabaseUpdate, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.database_update(p).await
        })
        .register::<notes::NotesDatabaseCreate, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.database_create(p).await
        })
        .register::<notes::NotesRowCreate, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.row_create(p).await
        })
        .register::<notes::NotesRowPreview, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.row_preview(p).await
        })
        .register::<notes::NotesRowAttach, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.row_attach(p).await
        })
        .register::<notes::NotesTree, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.tree(p).await
        })
        .register::<notes::NotesCreate, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.create(p).await
        })
        .register::<notes::NotesDelete, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.delete(p).await
        })
        .register::<notes::NotesRestore, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.restore(p).await
        })
        .register::<notes::NotesTags, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.tags(p).await
        })
        .register::<notes::NotesWithTag, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.with_tag(p).await
        })
        .register::<notes::NotesBacklinks, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.backlinks(p).await
        })
        .register::<notes::NotesResolve, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.resolve(p).await
        })
        .register::<notes::NotesRender, _, _>(|s, ctx, p| async move {
            notes_on(&s)?;
            let owner = ctx.streams.and_then(|streams| streams.generation());
            s.notes.render_for(p, owner).await
        })
        .register::<notes::NotesImagesCurrent, _, _>(|s, ctx, p| async move {
            notes_on(&s)?;
            let owner = ctx.streams.and_then(|streams| streams.generation());
            s.notes.images_current(p, owner).await
        })
        .register::<notes::NotesAttach, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.attach(p).await
        })
        .register::<notes::NotesTemplates, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.templates(p).await
        })
        .register::<notes::NotesRename, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.rename(p).await
        })
        .register::<notes::NotesRenameStatus, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.rename_status(p).await
        })
        .register::<notes::NotesRewriteReply, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.rewrite_reply(p).await
        })
        .register::<notes::NotesDaily, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.daily(p).await
        })
        .register::<notes::NotesSelectResponseTarget, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.select_response_target(p).await
        })
        .register::<notes::NotesAppendResponse, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            super::response_note::append(s, p).await
        })
        .register::<notes::NotesAppend, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.append(p).await
        })
        .register::<notes::NotesCaptureStatus, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            s.notes.capture_status(p).await
        })
        .register::<notes::NotesInsertSummary, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            super::summary::insert(s, p).await
        })
        .register::<notes::NotesInsertPreview, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            super::insert_note::preview(s, p).await
        })
        .register::<notes::NotesInsert, _, _>(|s, _, p| async move {
            notes_on(&s)?;
            super::insert_note::insert(s, p).await
        })
        .register::<search::SearchQueryStream, _, _>(|s, ctx, p| async move {
            search_on(&s)?;
            s.search.query(ctx, p).await
        })
        .register::<search::SearchNotes, _, _>(|s, _, p| async move {
            search_on(&s)?;
            s.search.notes(p).await
        })
        .register::<search::SearchSaved, _, _>(|s, _, p| async move {
            search_on(&s)?;
            s.search.saved(p).await
        })
        .register::<search::SearchSave, _, _>(|s, _, p| async move {
            search_on(&s)?;
            s.search.save(p).await
        })
        .register::<search::SearchUnsave, _, _>(|s, _, p| async move {
            search_on(&s)?;
            s.search.unsave(p).await
        })
        .register::<activity::ActivityIngest, _, _>(
            |s, _, p| async move { s.activity.ingest(p).await },
        )
        .register::<activity::ActivityGetStatus, _, _>(|s, _, p| async move {
            s.activity.status(p).await
        })
        .register::<activity::ActivityRules, _, _>(
            |s, _, p| async move { s.activity.rules(p).await },
        )
        .register::<activity::ActivitySetRules, _, _>(|s, _, p| async move {
            s.activity.set_rules(p).await
        })
        .register::<activity::ActivityDay, _, _>(|s, _, p| async move { s.activity.day(p).await })
        .register::<activity::ActivityRange, _, _>(
            |s, _, p| async move { s.activity.range(p).await },
        )
        .register::<activity::ActivityExport, _, _>(
            |s, _, p| async move { s.activity.export(p).await },
        )
}
