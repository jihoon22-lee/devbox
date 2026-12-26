//! The preview and the insert over a real vault and secret store: what is shown, where it goes,
//! what is refused and what reaches the log.
use super::insert_note::{insert, preview};
use super::state::Services;
use devbox_notes::{
    InsertNote, InsertPlace, InsertPreview, InsertSource, InsertTarget, NotesError, PreviewInsert,
};
use devbox_protocol::Fail;
use devbox_secrets::{SecretsService, SetSecret, crypto::Key};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};
use tracing::field::{Field, Visit};
use tracing::span;

/// Services whose secret store holds `values` under a fixture key, so no key store is asked.
pub(super) async fn fixture(values: &[&str]) -> (tempfile::TempDir, Arc<Services>) {
    let home = tempfile::tempdir().expect("owned fixture home");
    std::fs::create_dir(home.path().join("notes")).expect("owned vault");
    std::fs::write(home.path().join("notes/chosen.md"), "original note\n").expect("owned note");
    let mut services = super::build_services_for_test(home.path());
    let secrets = SecretsService::with_key(
        services.db.clone(),
        services.paths.clone(),
        Key::from_bytes([5; 32]),
    )
    .await
    .expect("fixture key");
    for (at, value) in values.iter().enumerate() {
        let (name, value) = (format!("VALUE_{at}"), (*value).to_owned());
        secrets
            .set(SetSecret { name, value })
            .await
            .expect("fixture value");
    }
    Arc::get_mut(&mut services).expect("sole owner").secrets = Arc::new(secrets);
    (home, services)
}
fn chosen() -> InsertPlace {
    InsertPlace::Existing {
        path: "chosen.md".into(),
    }
}
fn new_place(title: &str, template: Option<&str>) -> InsertPlace {
    InsertPlace::New {
        folder: "ops".into(),
        title: title.into(),
        template: template.map(str::to_owned),
    }
}
fn web_run(label: &str) -> InsertSource {
    InsertSource::Run {
        id: "r1".into(),
        label: label.into(),
    }
}
async fn ask(
    s: &Arc<Services>,
    place: InsertPlace,
    text: &str,
    sources: Vec<InsertSource>,
) -> Result<InsertPreview, Fail<NotesError>> {
    let text = text.to_owned();
    preview(
        s.clone(),
        PreviewInsert {
            place,
            text,
            sources,
        },
    )
    .await
}
/// What the app sends for a preview the user agreed to.
fn agreed(place: InsertPlace, shown: InsertPreview) -> InsertNote {
    let target = match place {
        InsertPlace::Existing { path } => InsertTarget::Existing {
            path,
            rev: shown.rev.expect("version of the note"),
        },
        InsertPlace::New {
            folder,
            title,
            template,
        } => InsertTarget::New {
            folder,
            title,
            template,
        },
    };
    InsertNote {
        vault: shown.vault,
        check_only: false,
        target,
        text: shown.text,
        operation_id: uuid::Uuid::new_v4().simple().to_string(),
    }
}
async fn store(s: &Services, name: &str, value: &str) {
    let (name, value) = (name.to_owned(), value.to_owned());
    s.secrets
        .set(SetSecret { name, value })
        .await
        .expect("fixture value");
}
pub(super) fn lock_secrets(s: &mut Arc<Services>) {
    let locked = SecretsService::new(s.db.clone(), s.paths.clone());
    Arc::get_mut(s).expect("sole owner").secrets = Arc::new(locked);
}
fn refused<T>(result: Result<T, Fail<NotesError>>, expected: NotesError) {
    assert!(
        matches!(&result, Err(Fail::Domain(error)) if *error == expected),
        "{:?}",
        result.err()
    );
}

#[tokio::test]
async fn two_log_lines_with_a_secret_are_shown_without_it_and_nothing_is_written() {
    let (home, s) = fixture(&["owned-preview-value"]).await;
    let out = ask(
        &s,
        chosen(),
        "a owned-preview-value\nb owned-preview-value\n",
        vec![web_run("owned-preview-value 실행")],
    )
    .await
    .expect("preview");
    assert_eq!(out.masked, 3);
    assert!(!out.text.contains("owned-preview-value"), "{}", out.text);
    assert!(
        out.text
            .starts_with("출처: [\\[REDACTED\\] 실행](devbox:run/r1) · "),
        "{}",
        out.text
    );
    assert!(
        out.text
            .ends_with("\n\n```text\na [REDACTED]\nb [REDACTED]\n```")
    );
    assert_eq!(out.path, "chosen.md");
    let disk = s
        .notes
        .read(devbox_notes::NotePath { path: out.path })
        .await;
    let disk = disk.expect("note");
    assert_eq!(out.rev, Some(disk.rev));
    assert_eq!(disk.text, "original note\n");
    let entries = std::fs::read_dir(home.path().join("notes")).expect("vault");
    assert_eq!(entries.count(), 1);
}

#[tokio::test]
async fn a_shown_text_stays_as_it_is_with_short_stored_values() {
    let (_home, s) = fixture(&["run", "text", "dev"]).await;
    let first = ask(&s, chosen(), "run text dev", vec![web_run("web")])
        .await
        .expect("preview");
    for value in ["run", "text", "dev"] {
        assert!(!first.text.contains(value), "{}", first.text);
    }
    let again = ask(&s, new_place("Title", None), &first.text, Vec::new())
        .await
        .expect("preview again");
    assert_eq!((again.text, again.masked), (first.text, 0));
}

#[tokio::test]
async fn a_new_note_gets_the_first_free_name_without_taking_it() {
    let (home, s) = fixture(&[]).await;
    let vault = home.path().join("notes");
    let free = ask(&s, new_place(" 장애 ", None), "x", Vec::new())
        .await
        .expect("preview");
    assert_eq!((free.path.as_str(), free.rev), ("ops/장애.md", None));
    assert!(!vault.join("ops").exists());
    std::fs::create_dir_all(vault.join("ops/장애 2.md")).expect("a folder takes a name too");
    std::fs::write(vault.join("ops/장애.md"), "old\n").expect("owned note");
    let next = ask(&s, new_place("장애", None), "x", Vec::new())
        .await
        .expect("preview");
    assert_eq!(next.path, "ops/장애 3.md");
    assert!(!vault.join(&next.path).exists());
}

#[tokio::test]
async fn a_missing_note_and_a_wrong_new_one_are_refused_as_elsewhere() {
    let (home, s) = fixture(&[]).await;
    let missing = InsertPlace::Existing {
        path: "gone.md".into(),
    };
    refused(
        ask(&s, missing, "x", Vec::new()).await,
        NotesError::NotFound,
    );
    refused(
        ask(&s, new_place("//", None), "x", Vec::new()).await,
        NotesError::InvalidName,
    );
    refused(
        ask(&s, new_place("a", Some("none")), "x", Vec::new()).await,
        NotesError::InvalidTemplate {
            problem: devbox_notes::TemplateProblem::NotFound,
        },
    );
    let templates = home
        .path()
        .join("notes")
        .join(&s.notes.settings().templates_folder);
    std::fs::create_dir_all(&templates).expect("templates");
    std::fs::write(templates.join("odd.md"), "{{nope}}").expect("template");
    refused(
        ask(&s, new_place("a", Some("odd")), "x", Vec::new()).await,
        NotesError::InvalidTemplate {
            problem: devbox_notes::TemplateProblem::UnknownPlaceholder,
        },
    );
    refused(
        ask(&s, chosen(), "\n", Vec::new()).await,
        NotesError::InvalidInput,
    );
}

#[tokio::test]
async fn a_locked_store_with_values_shows_nothing() {
    let (_home, mut s) = fixture(&["owned-preview-value"]).await;
    lock_secrets(&mut s);
    refused(
        ask(&s, chosen(), "x", Vec::new()).await,
        NotesError::SecretsLocked,
    );
}

#[tokio::test]
async fn what_the_preview_shows_always_goes_in() {
    let (home, s) = fixture(&["run", "text", "dev"]).await;
    for place in [chosen(), new_place("safe", None)] {
        for sources in [vec![web_run("web run")], Vec::new()] {
            let picked = "run text dev\n<!-- devbox:insert:x -->\r\n```\n";
            let shown = ask(&s, place.clone(), picked, sources).await;
            let shown = shown.expect("preview");
            let (path, text) = (shown.path.clone(), shown.text.clone());
            let done = insert(s.clone(), agreed(place.clone(), shown)).await;
            assert_eq!(done.expect("inserted").path, path);
            let saved = std::fs::read_to_string(home.path().join("notes").join(&path));
            let saved = saved.expect("note");
            assert!(saved.ends_with(&format!(" -->\n{text}\n")), "{saved}");
        }
    }
}

#[tokio::test]
async fn a_value_stored_after_the_preview_is_not_written() {
    let (home, s) = fixture(&[]).await;
    let shown = ask(&s, chosen(), "a later-stored-value", vec![web_run("web")]).await;
    let p = agreed(chosen(), shown.expect("preview"));
    store(&s, "LATER", "later-stored-value").await;
    refused(insert(s.clone(), p).await, NotesError::InsertHasSecret);
    let vault = home.path().join("notes");
    let saved = std::fs::read(vault.join("chosen.md")).expect("note");
    assert_eq!(saved, b"original note\n");
    assert_eq!(std::fs::read_dir(vault).expect("vault").count(), 1);
}

#[tokio::test]
async fn a_finished_insert_answers_while_the_store_is_locked() {
    let (_home, mut s) = fixture(&["owned-preview-value"]).await;
    let shown = ask(&s, chosen(), "x", Vec::new()).await.expect("preview");
    let p = agreed(chosen(), shown);
    let done = insert(s.clone(), p.clone()).await.expect("inserted");
    lock_secrets(&mut s);
    let again = insert(s.clone(), p.clone()).await;
    assert_eq!(again.expect("the same answer"), done);
    let rev = done.rev;
    let other = InsertNote {
        target: InsertTarget::Existing {
            path: done.path,
            rev,
        },
        operation_id: uuid::Uuid::new_v4().simple().to_string(),
        ..p
    };
    refused(insert(s, other).await, NotesError::SecretsLocked);
}

/// Keeps every field of every event as one text.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<String>>);
impl Visit for Log {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let mut out = self.0.lock().expect("log");
        writeln!(out, "{}={value:?}", field.name()).expect("a string takes every write");
    }
}
impl tracing::Subscriber for Log {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, attributes: &span::Attributes<'_>) -> span::Id {
        attributes.record(&mut self.clone());
        span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, values: &span::Record<'_>) {
        values.record(&mut self.clone());
    }
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        event.record(&mut self.clone());
    }
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}

#[tokio::test]
async fn the_log_has_counts_and_neither_paths_nor_text() {
    let (_home, s) = fixture(&["owned-preview-value"]).await;
    let log = Log::default();
    let guard = tracing::subscriber::set_default(log.clone());
    let text = "private-line owned-preview-value";
    ask(&s, chosen(), text, vec![web_run("private-label")])
        .await
        .expect("preview");
    let missing = InsertPlace::Existing {
        path: "private-path.md".into(),
    };
    refused(
        ask(&s, missing, text, Vec::new()).await,
        NotesError::NotFound,
    );
    drop(guard);
    let logged = log.0.lock().expect("log").clone();
    assert!(logged.contains("masked=1"), "{logged}");
    for private in ["private-", "owned-preview-value", "chosen"] {
        assert!(!logged.contains(private), "{logged}");
    }
}

#[tokio::test]
async fn the_log_of_an_insert_has_its_kind_and_result_only() {
    let (_home, s) = fixture(&[]).await;
    let vault = s.notes.insert_vault().await.expect("vault");
    let private = |target, text: &str| InsertNote {
        vault: vault.clone(),
        check_only: false,
        target,
        text: text.into(),
        operation_id: uuid::Uuid::new_v4().simple().to_string(),
    };
    let new = || InsertTarget::New {
        folder: "private-folder".into(),
        title: "private-title".into(),
        template: None,
    };
    store(&s, "PRIVATE_NAME", "private-value").await;
    let log = Log::default();
    let guard = tracing::subscriber::set_default(log.clone());
    insert(s.clone(), private(new(), "private-line"))
        .await
        .expect("inserted");
    let refusal = insert(s.clone(), private(new(), "private-value")).await;
    refused(refusal, NotesError::InsertHasSecret);
    drop(guard);
    let logged = log.0.lock().expect("log").clone().to_lowercase();
    for expected in [
        "kind=\"new\"\ncode=\"ok\"\nbytes=12",
        "kind=\"new\"\ncode=\"notes.insert_has_secret\"\nbytes=13",
    ] {
        assert!(logged.contains(expected), "{logged}");
    }
    assert!(!logged.contains("private"), "{logged}");
}

#[tokio::test]
async fn review_title_and_filename_are_checked_before_preview_and_before_insert() {
    let (home, s) = fixture(&[]).await;
    let mut requests = Vec::new();
    // The second title is what the app makes from the task name after removing Markdown escapes.
    let transformed = r"owned\_value".replace('\\', "");
    for title in ["  owned_value  ", &transformed, "owned#_value"] {
        let place = new_place(title, None);
        let shown = ask(&s, place.clone(), "safe body", vec![])
            .await
            .expect("initial preview");
        requests.push((place.clone(), agreed(place, shown)));
    }
    store(&s, "TITLE", "owned_value").await;
    for (place, request) in requests {
        refused(
            ask(&s, place, "safe body", vec![]).await,
            NotesError::InsertTitleHasSecret,
        );
        refused(
            insert(s.clone(), request).await,
            NotesError::InsertTitleHasSecret,
        );
        assert!(!s.paths.data_dir.join("notes-rename/inserts").exists());
    }
    assert!(!home.path().join("notes/ops").exists());
}

#[tokio::test]
async fn review_rendered_prefix_is_checked_in_preview() {
    let (home, s) = fixture(&["owned_value"]).await;
    let vault = home.path().join("notes");
    let templates = vault.join(&s.notes.settings().templates_folder);
    std::fs::create_dir_all(&templates).expect("templates");
    for (name, template) in [
        ("log", "---\ntitle: owned_{{title}}\n---\n"),
        ("log", "# owned_{{title}}\n"),
        ("log", "---\ntitle: \"owned\\u005f{{title}}\"\n---\n"),
        ("owned_value", "# {{title}}\n"),
    ] {
        std::fs::write(templates.join(format!("{name}.md")), template).expect("template");
        refused(
            ask(&s, new_place("value", Some(name)), "safe", vec![]).await,
            NotesError::InsertTitleHasSecret,
        );
    }
    assert!(!vault.join("ops").exists());
    assert!(!s.paths.data_dir.join("notes-rename/inserts").exists());
}

#[tokio::test]
async fn review_rendered_prefix_is_checked_again_after_a_template_change() {
    let (home, s) = fixture(&["owned_value"]).await;
    let vault = home.path().join("notes");
    let templates = vault.join(&s.notes.settings().templates_folder);
    std::fs::create_dir_all(&templates).expect("templates");
    let path = templates.join("log.md");
    std::fs::write(&path, "# {{title}}\n").expect("safe template");
    let place = new_place("value", Some("log"));
    let shown = ask(&s, place.clone(), "safe", vec![])
        .await
        .expect("preview");
    std::fs::write(path, "---\ntitle: owned_{{title}}\n---\n").expect("changed template");
    refused(
        insert(s.clone(), agreed(place, shown)).await,
        NotesError::InsertTitleHasSecret,
    );
    assert!(!vault.join("ops").exists());
    assert!(!s.paths.data_dir.join("notes-rename/inserts").exists());
}

#[tokio::test]
async fn review_a_preview_does_not_follow_the_daemon_to_another_vault() {
    let (_home, a) = fixture(&[]).await;
    let (home, b) = fixture(&[]).await;
    for place in [new_place("New", None), chosen()] {
        let shown = ask(&a, place.clone(), "safe body", vec![])
            .await
            .expect("preview");
        let mut request = agreed(place, shown);
        refused(
            insert(b.clone(), request.clone()).await,
            NotesError::InsertVaultChanged,
        );
        request.check_only = true;
        refused(
            insert(b.clone(), request).await,
            NotesError::AppendUncertain,
        );
    }
    assert!(!home.path().join("notes/ops").exists());
    assert_eq!(
        std::fs::read_to_string(home.path().join("notes/chosen.md")).expect("fixture"),
        "original note\n"
    );
}

#[tokio::test]
async fn a_secret_created_by_a_collision_suffix_does_not_enter_a_receipt() {
    let (home, s) = fixture(&[]).await;
    let place = new_place("log", None);
    let shown = ask(&s, place.clone(), "safe", vec![]).await.expect("shown");
    let folder = home.path().join("notes/ops");
    std::fs::create_dir(&folder).expect("folder");
    std::fs::write(folder.join("log.md"), "another").expect("first name");
    store(&s, "SUFFIX", "log 2.md").await;
    refused(
        ask(&s, place.clone(), "safe", vec![]).await,
        NotesError::InsertTitleHasSecret,
    );
    refused(
        insert(s.clone(), agreed(place, shown)).await,
        NotesError::InsertTitleHasSecret,
    );
    assert!(!folder.join("log 2.md").exists());
    assert!(!s.paths.data_dir.join("notes-rename/inserts").exists());
}
