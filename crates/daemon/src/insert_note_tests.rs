//! The preview over a real vault and secret store: what is shown, where it would go and what
//! reaches the log.
use super::insert_note::preview;
use super::state::Services;
use devbox_notes::{InsertPlace, InsertPreview, InsertSource, NotesError, PreviewInsert};
use devbox_protocol::Fail;
use devbox_secrets::{SecretsService, SetSecret, crypto::Key};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};
use tracing::field::{Field, Visit};
use tracing::span;

/// Services whose secret store holds `values` under a fixture key, so no key store is asked.
async fn fixture(values: &[&str]) -> (tempfile::TempDir, Arc<Services>) {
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
fn refused(result: Result<InsertPreview, Fail<NotesError>>, expected: NotesError) {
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
    let locked = SecretsService::new(s.db.clone(), s.paths.clone());
    Arc::get_mut(&mut s).expect("sole owner").secrets = Arc::new(locked);
    refused(
        ask(&s, chosen(), "x", Vec::new()).await,
        NotesError::SecretsLocked,
    );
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
