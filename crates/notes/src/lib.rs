//! Note vault rules: frontmatter, wiki/Markdown links and backlinks, templates,
//! image attachments, sanitized rendering and the `index.db` `notes` domain.
//! Every write goes through `devbox-documents`. Note text, titles and paths are
//! never written to logs. They are in an error's detail only when a row or a
//! definition is not changed or made: what is in the way, or the notes that have an ID.
mod append_once;
pub mod attachments;
mod cell_types;
mod code_spans;
mod daily;
mod daily_ops;
mod database_create;
mod database_index;
mod database_model;
mod database_pages;
mod database_query;
mod database_view;
mod definition;
mod definition_edit;
mod definition_json;
mod response_append;
mod response_journal;
mod response_model;
pub use response_model::*;
pub mod frontmatter;
mod ids;
mod image_checks;
mod index;
mod insert;
mod insert_model;
mod insert_text;
pub mod links;
mod model;
mod nesting;
mod ops;
mod pace;
mod properties;
mod properties_write;
mod reading;
mod rename;
mod rename_edits;
mod rename_journal;
mod rename_resume;
pub mod render;
mod row_ops;
mod service;
mod settings;
mod tagged;
pub mod templates;
mod tree;
mod updates;
mod vault;

pub use cell_types::ValueProblem;
pub use daily::{SUMMARY_END, replace_summary, summary_start};
pub use database_index::RowProblem;
pub use database_model::*;
pub use definition::{
    Choice, Definition, DefinitionProblem, Dir, Field, FieldType, Filter, Op, ProblemKind, Sort,
    View, ViewType,
};
use devbox_protocol::{Done, Exporter, method, topic};
pub use index::{NOTES_SCHEMA, NoSink, NoteSink, SinkNote};
pub use insert_model::*;
pub use insert_text::{DevboxLink, compose, devbox_link, masked_label};
pub use model::*;
pub use ops::InsertCandidate;
pub use properties::CellValue;
pub use rename::StopAt;
pub use service::{Clock, NotesConfig, NotesService, PcName, Today};
pub use settings::{NotesSettings, SettingsError};
pub use tagged::{TaggedNote, TaggedNotes, WithTag};

method!(pub NotesRead = "notes.read", query, NotePath => NoteContent, NotesError);
method!(pub NotesDatabaseView = "notes.database_view", query, ViewParams => DatabaseView, NotesError);
method!(pub NotesRow = "notes.row", query, RowParams => RowOfNote, NotesError);
method!(pub NotesRowUpdate = "notes.row_update", mutation, UpdateRow => RowUpdated, NotesError);
method!(pub NotesDatabaseUpdate = "notes.database_update", mutation, UpdateDatabase => DatabaseUpdated, NotesError);
method!(pub NotesDatabaseCreate = "notes.database_create", mutation, CreateDatabase => DatabaseCreated, NotesError);
method!(pub NotesRowCreate = "notes.row_create", mutation, CreateRow => RowMade, NotesError);
method!(pub NotesRowPreview = "notes.row_preview", query, PreviewRow => RowPreview, NotesError);
method!(pub NotesRowAttach = "notes.row_attach", mutation, AttachRow => RowMade, NotesError);
method!(pub NotesTree = "notes.tree", query, TreeParams => NoteTree, NotesError);
method!(pub NotesCreate = "notes.create", mutation, CreateNote => CreatedNote, NotesError);
method!(pub NotesDelete = "notes.delete", mutation(reversible), NotePath => Trashed, NotesError);
method!(pub NotesRestore = "notes.restore", mutation, RestoreNote => Done, NotesError);
method!(pub NotesTags = "notes.tags", query, NoParams => Tags, NotesError);
method!(pub NotesWithTag = "notes.with_tag", query, WithTag => TaggedNotes, NotesError);
method!(pub NotesBacklinks = "notes.backlinks", query, NotePath => Backlinks, NotesError);
method!(pub NotesResolve = "notes.resolve", query, ResolveLink => ResolvedLink, NotesError);
method!(pub NotesRender = "notes.render", query, RenderNote => RenderedNote, NotesError);
method!(pub NotesImagesCurrent = "notes.images_current", query, CheckNoteImages => ImageCheck, NotesError);
method!(pub NotesAttach = "notes.attach", mutation, AttachImage => Attached, NotesError);
method!(pub NotesTemplates = "notes.templates", query, NoParams => Templates, NotesError);
method!(pub NotesRename = "notes.rename", mutation, RenameNote => RenameStarted, NotesError);
method!(pub NotesRenameStatus = "notes.rename_status", query, RenameOp => RenameStatus, NotesError);
method!(pub NotesRewriteReply = "notes.rewrite_reply", mutation, RewriteReply => Done, NotesError);
method!(pub NotesDaily = "notes.daily", mutation, DailyParams => DailyNote, NotesError);
method!(pub NotesAppend = "notes.append", mutation, AppendNote => Appended, NotesError);
method!(pub NotesCaptureStatus = "notes.capture_status", query, CaptureCheck => CaptureStatus, NotesError);
method!(pub NotesInsertSummary = "notes.insert_summary", mutation, InsertSummary => SummaryInserted, NotesError);
method!(pub NotesSelectResponseTarget = "notes.select_response_target", mutation, SelectResponseNote => ResponseNoteSelection, NotesError);
method!(pub NotesAppendResponse = "notes.append_response", mutation, AppendResponseNote => ResponseNoteAppended, NotesError);
method!(pub NotesInsertPreview = "notes.insert_preview", query, PreviewInsert => InsertPreview, NotesError);
method!(pub NotesInsert = "notes.insert", mutation, InsertNote => InsertedNote, NotesError);
topic!(pub NotesChangedTopic = "notes.changed", NotesChanged);
topic!(pub NotesRewriteRequestTopic = "notes.rewrite_request", RewriteRequest);
topic!(pub NotesRenameIncompleteTopic = "notes.rename_incomplete", RenameIncomplete);

pub fn export<X: Exporter>(x: &mut X) {
    x.method::<NotesRead>();
    x.method::<NotesDatabaseView>();
    x.method::<NotesRow>();
    x.method::<NotesRowUpdate>();
    x.method::<NotesDatabaseUpdate>();
    x.method::<NotesDatabaseCreate>();
    x.method::<NotesRowCreate>();
    x.method::<NotesRowPreview>();
    x.method::<NotesRowAttach>();
    x.method::<NotesSelectResponseTarget>();
    x.method::<NotesAppendResponse>();
    x.method::<NotesTree>();
    x.method::<NotesCreate>();
    x.method::<NotesDelete>();
    x.method::<NotesRestore>();
    x.method::<NotesTags>();
    x.method::<NotesWithTag>();
    x.method::<NotesBacklinks>();
    x.method::<NotesResolve>();
    x.method::<NotesRender>();
    x.method::<NotesImagesCurrent>();
    x.method::<NotesAttach>();
    x.method::<NotesTemplates>();
    x.method::<NotesRename>();
    x.method::<NotesRenameStatus>();
    x.method::<NotesRewriteReply>();
    x.method::<NotesDaily>();
    x.method::<NotesAppend>();
    x.method::<NotesCaptureStatus>();
    x.method::<NotesInsertSummary>();
    x.method::<NotesInsertPreview>();
    x.method::<NotesInsert>();
    x.topic::<NotesChangedTopic>();
    x.topic::<NotesRewriteRequestTopic>();
    x.topic::<NotesRenameIncompleteTopic>();
}

pub(crate) type R<T> = Result<T, devbox_protocol::Fail<NotesError>>;

#[cfg(test)]
mod daily_guard_tests;
#[cfg(test)]
mod daily_tests;
#[cfg(test)]
mod database_create_tests;
#[cfg(test)]
mod database_index_tests;
#[cfg(test)]
mod database_missing_tests;
#[cfg(test)]
mod database_query_tests;
#[cfg(test)]
mod database_review_tests;
#[cfg(test)]
mod database_view_tests;
#[cfg(test)]
mod definition_edit_tests;
#[cfg(test)]
mod definition_tests;
#[cfg(test)]
mod fixture;
#[cfg(test)]
mod index_tests;
#[cfg(test)]
mod rename_guard_tests;
#[cfg(test)]
mod rename_tests;
#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod row_ops_tests;
#[cfg(test)]
mod sink_tests;
#[cfg(test)]
mod tagged_tests;
#[cfg(test)]
mod vault_copy_tests;
#[cfg(test)]
mod vault_tests;

#[cfg(test)]
mod scope_tests;

#[cfg(test)]
mod response_append_tests;

#[cfg(test)]
mod response_append_recovery_tests;

#[cfg(test)]
mod response_append_dirty_tests;

#[cfg(test)]
mod insert_tests;

#[cfg(test)]
mod properties_tests;

#[cfg(test)]
mod properties_write_tests;

#[cfg(test)]
mod reading_tests;

#[cfg(test)]
mod reading_guard_tests;
