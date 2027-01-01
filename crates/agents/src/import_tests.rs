//! What is stored of a conversation that was read, and what is refused before a tool is asked. The
//! tools themselves are read in `crates/cli/tests/chat_import.rs`.

use super::*;
use crate::chat::{store::ReadChat, test_fixture::Fixture};
use devbox_harness::model::{ChatRequest, ItemStatus};
use serde_json::json;
use std::path::PathBuf;

const ID: &str = "11111111-2222-4333-8444-555555555555";

fn said(at_ms: Option<i64>, text: impl Into<String>) -> PastItem {
    PastItem {
        turn: Some("t".into()),
        at_ms,
        body: ChatItemBody::User {
            text: text.into(),
            instruction: None,
            images: vec![],
        },
    }
}

fn texts(items: &[StoredItem]) -> Vec<&str> {
    let texts = items.iter().map(|item| match &item.item {
        ChatItemBody::User { text, .. } => text.as_str(),
        ChatItemBody::Notice {
            code: NoticeCode::ImportCut,
            level: NoticeLevel::Info,
            text,
        } if text.is_empty() => "cut",
        _ => "?",
    });
    texts.collect()
}

#[test]
fn the_end_of_a_long_history_is_kept() {
    let items = |count: usize| (1..=count).map(|n| said(Some(n as i64), n.to_string()));
    let whole = history(items(1000).collect(), false, 7);
    assert_eq!((whole.len(), whole[0].at_ms), (1000, 1));
    let cut = history(items(1001).collect(), false, 7);
    assert_eq!((cut.len(), cut[0].at_ms, cut[1].at_ms), (1001, 2, 2));
    assert_eq!(texts(&cut)[..2], ["cut", "2"]);
    assert_eq!(texts(&cut)[1000], "1001");
    // The tool had more than it told.
    assert_eq!(
        texts(&history(items(2).collect(), true, 7)),
        ["cut", "1", "2"]
    );
    assert_eq!(texts(&history(vec![], true, 7)), ["cut"]);
    assert_eq!(history(vec![], false, 7), []);

    // 40 of one mebibyte: the limit of one item, and more than the limit of all.
    let large = (0..40).map(|_| said(None, "가".repeat(1024 * 1024)));
    let cut = history(large.collect(), false, 7);
    let size = |item: &StoredItem| serde_json::to_vec(item).expect("item").len();
    let bytes: usize = cut.iter().map(size).sum();
    assert_eq!(texts(&cut)[0], "cut");
    assert!((30 << 20..=32 << 20).contains(&bytes), "{bytes}");
}

#[test]
fn an_item_is_closed_and_has_a_time() {
    let request: ChatRequest = serde_json::from_value(json!({"id":"r","kind":"command"}))
        .expect("a stored request may lack anything else");
    let asked = PastItem {
        body: ChatItemBody::Request(Box::new(request)),
        ..said(Some(2), "")
    };
    let stored = history(vec![said(Some(1), "a"), asked, said(None, "b")], false, 7);
    assert_eq!(texts(&stored), ["a", "b"]);
    let place = |item: &StoredItem| (item.at_ms, item.generation, item.turn.clone());
    let turn = Some("t".to_owned());
    let places: Vec<_> = stored.iter().map(place).collect();
    assert_eq!(places, [(1, 0, turn.clone()), (7, 0, turn)]);
}

#[test]
fn a_title_is_masked_before_it_is_cut() {
    let token = format!("ghp_{}", "a1B2".repeat(9));
    let title = shown(&format!("{} {token}", "가".repeat(190)));
    assert!(!title.contains("ghp_"), "{title}");
    assert_eq!(shown(&"나".repeat(300)).chars().count(), 200);
}

struct Home {
    f: Fixture,
    work: PathBuf,
}

/// Claude Code is only looked at through its files, here in the fixture's own home folder.
impl Home {
    fn new() -> Self {
        let f = Fixture::new();
        let work = f.svc.paths.home.join("작업.a");
        std::fs::create_dir(&work).expect("owned folder");
        Self { f, work }
    }

    fn talk(&self, id: &str) {
        let name = devbox_harness::adapter::claude::past::project_name(&self.folder());
        let project = self.f.svc.paths.home.join(".claude/projects").join(name);
        std::fs::create_dir_all(&project).expect("owned folder");
        std::fs::write(project.join(format!("{id}.jsonl")), "{}\n").expect("owned record");
    }

    fn folder(&self) -> String {
        let real = self.work.canonicalize().expect("folder");
        real.to_str().expect("folder").to_owned()
    }

    fn ask(&self, request: &str, id: &str) -> ImportSession {
        ImportSession {
            request_id: request.into(),
            profile: "claude".into(),
            folder: self.folder(),
            conversation: id.into(),
            project_id: None,
            alone: false,
        }
    }

    async fn import(&self, p: ImportSession) -> std::result::Result<ImportedSession, AgentsError> {
        match self.f.svc.import_session(p).await {
            Ok(imported) => Ok(imported),
            Err(Fail::Domain(error)) => Err(error),
            Err(Fail::Internal(error)) => panic!("{error}"),
        }
    }

    async fn count(&self) -> i64 {
        let count = |tx: &Transaction<'_>| {
            tx.query_row("SELECT count(*) FROM agents_tasks", [], |row| row.get(0))
        };
        self.f.svc.db.read(count).await.expect("count")
    }
}

#[tokio::test]
async fn an_imported_conversation_is_a_task_that_is_over() {
    let home = Home::new();
    home.talk(ID);
    let ImportedSession { task, existing } =
        home.import(home.ask("one", ID)).await.expect("imported");
    assert!(!existing);
    let at = task.closed_ms;
    assert_eq!((at, at), (Some(task.created_ms), Some(task.updated_ms)));
    let shown = serde_json::to_value(&task).expect("task");
    let expected = json!({
        "state": "closed", "closedHow": "imported", "imported": true, "location": "directory",
        "workdir": home.folder(), "sessionId": null, "port": 0, "prompt": "", "mode": "chat",
        "projectId": null, "profile": "claude",
        "chat": {"generation": 0, "process": "off", "waiting": 0, "unknown": false},
    });
    for (name, value) in expected.as_object().expect("fields") {
        assert_eq!(&shown[name], value, "{name}");
    }
    assert!(task.title.starts_with("Claude Code 20"), "{}", task.title);
    let id = task.id.clone();
    let row = home.f.svc.db.read(move |tx| chats::read(tx, &id)).await;
    let ReadChat::Found(row) = row.expect("read") else {
        panic!("no conversation");
    };
    assert_eq!((row.generation, row.change, row.adapter), (0, 0, None));
    let used = Conversation {
        id: ID.into(),
        used: true,
    };
    let expected = ChatRecord {
        tool: "claude".into(),
        process: ChatProcess::Off,
        conversation: Some(used),
        ..Default::default()
    };
    assert_eq!(row.record, expected);
}

#[tokio::test]
async fn one_request_makes_one_task() {
    let home = Home::new();
    home.talk(ID);
    let first = home.import(home.ask("one", ID)).await.expect("imported");
    let again = home.import(home.ask("one", ID)).await.expect("the same");
    assert_eq!(again, first);
    // The answer to the question about other programs makes no other request of it.
    let alone = ImportSession {
        alone: true,
        ..home.ask("one", ID)
    };
    assert_eq!(home.import(alone).await, Ok(first.clone()));
    let other = home.import(home.ask("one", &ID.replace('1', "2"))).await;
    let title = first.task.title.clone();
    assert_eq!(other, Err(AgentsError::RequestReused { title }));
    let existing = home.import(home.ask("two", ID)).await.expect("the first");
    let expected = ImportedSession {
        existing: true,
        ..first
    };
    assert_eq!(existing, expected);
    assert_eq!(home.count().await, 1);
}

#[tokio::test]
async fn what_came_in_while_it_was_read_is_found_by_the_write() {
    let home = Home::new();
    home.talk(ID);
    let (one, two, three) = tokio::join!(
        home.import(home.ask("one", ID)),
        home.import(home.ask("two", ID)),
        home.import(home.ask("one", ID)),
    );
    let all = [one, two, three].map(|imported| imported.expect("imported"));
    assert!(all.iter().all(|one| one.task == all[0].task));
    assert!(all.iter().any(|one| !one.existing));
    assert_eq!(home.count().await, 1);
}

#[tokio::test]
async fn what_cannot_be_is_refused_before_a_tool_is_asked() {
    let home = Home::new();
    let import = async |change: &dyn Fn(&mut ImportSession)| {
        let mut p = home.ask("one", ID);
        change(&mut p);
        let refused = home.import(p).await.expect_err("refused");
        serde_json::to_value(&refused).expect("error")
    };
    let invalid = json!({"code": "agents.invalid_input"});
    for id in ["", "11111111", "a\nb", &"a".repeat(1025)] {
        assert_eq!(import(&|p| p.conversation = id.into()).await, invalid);
    }
    assert_eq!(import(&|p| p.request_id = "a b".into()).await, invalid);
    let reason =
        |reason: &str| json!({"code": "agents.import_refused", "detail": {"reason": reason}});
    for tool in ["pi", "omp", "synth"] {
        let refused = import(&|p| p.profile = tool.into()).await;
        assert_eq!(refused, reason("changes"), "{tool}");
    }
    let asked = |profile: &str, folder: &str, cursor: Option<String>| GetImportCandidates {
        profile: profile.into(),
        folder: folder.into(),
        cursor,
    };
    let code = |error: Fail<AgentsError>| match error {
        Fail::Domain(error) => serde_json::to_value(&error).expect("error")["code"].clone(),
        Fail::Internal(error) => panic!("{error}"),
    };
    let candidates = async |p| home.f.svc.import_candidates(p).await.map_err(code);
    let no = ImportCandidates::No {
        reason: ImportRefusal::Changes,
    };
    // Not even the folder is looked at.
    for (profile, expected) in [
        ("claude", ImportCandidates::ById),
        ("pi", no.clone()),
        ("omp", no.clone()),
        ("synth", no),
    ] {
        assert_eq!(
            candidates(asked(profile, "/gone", None)).await,
            Ok(expected)
        );
    }
    let folder = home.folder();
    for (p, expected) in [
        (asked("none", &folder, None), "agents.profile_not_found"),
        (asked("codex", "/gone", None), "agents.folder_invalid"),
        (
            asked("codex", &folder, Some("a\n".into())),
            "agents.invalid_input",
        ),
        (
            asked("codex", &folder, Some("a".repeat(5000))),
            "agents.invalid_input",
        ),
    ] {
        assert_eq!(candidates(p).await, Err(json!(expected)));
    }

    assert_eq!(import(&|_| ()).await, reason("notFound"));
    home.talk(ID);
    let gone = import(&|p| p.folder = "/gone".into()).await;
    assert_eq!(gone["code"], "agents.folder_invalid");
    let elsewhere = home.f.svc.paths.home.to_str().expect("home").to_owned();
    assert_eq!(
        import(&|p| p.folder = elsewhere.clone()).await,
        reason("otherFolder")
    );
    let unlinked = import(&|p| p.project_id = Some("none".into())).await;
    assert_eq!(unlinked["code"], "agents.project_not_found");
    assert_eq!(home.count().await, 0);
}

#[tokio::test]
async fn the_items_are_stored_in_their_order() {
    let home = Home::new();
    let profile = crate::profile::resolve(&[], "codex").expect("builtin");
    let talk = PastTalk {
        id: "thread".into(),
        title: "제목".into(),
        folder: home.work.clone(),
        updated_ms: Some(5),
    };
    let running = PastItem {
        body: ChatItemBody::Command {
            command: "ls".into(),
            folder: None,
            output: Default::default(),
            exit_code: None,
            status: ItemStatus::Stopped,
        },
        ..said(None, "")
    };
    let items = vec![said(Some(1), "하나"), running];
    let new = taken(&profile, "codex", &home.work, None, talk, (items, true)).expect("taken");
    let id = new.task.id.clone();
    assert_eq!(new.task.title, "제목");
    let stored = home.f.svc.store_import(new, "one".into(), "hash".into());
    assert!(!stored.await.expect("stored").existing);
    let dump = home.f.dump(&id).await;
    let rows: Vec<_> = dump[2..]
        .iter()
        .map(|row| &row[..row.find('{').expect("body")])
        .collect();
    assert_eq!(
        rows,
        ["1past:11notice0", "2past:22user0", "3past:33command0"]
    );
    assert_eq!(home.f.row(&id).await.change, 3);
}

#[tokio::test]
async fn a_page_names_the_tasks_that_have_its_conversations() {
    let home = Home::new();
    let profile = crate::profile::resolve(&[], "codex").expect("builtin");
    let talk = |id: &str| PastTalk {
        id: id.into(),
        title: String::new(),
        folder: home.work.clone(),
        updated_ms: Some(5),
    };
    let odd = r#"a"b\c"#;
    let mut tasks = vec![];
    for id in ["had", odd] {
        let new = taken(
            &profile,
            "codex",
            &home.work,
            None,
            talk(id),
            (vec![], false),
        );
        let new =
            home.f
                .svc
                .store_import(new.expect("taken"), format!("r{}", tasks.len()), "".into());
        tasks.push(new.await.expect("stored").task);
    }
    let talks = ["had", "none", odd, "ha"].map(talk).to_vec();
    let of = |tool: &'static str| {
        let talks = talks.clone();
        home.f.svc.db.read(move |tx| candidates(tx, tool, talks))
    };
    let named: Vec<_> = of("codex")
        .await
        .expect("read")
        .into_iter()
        .map(|one| one.task)
        .collect();
    let task = |of: &AgentTask| {
        Some(TaskRef {
            id: of.id.clone(),
            title: of.title.clone(),
            closed: true,
        })
    };
    assert_eq!(named, [task(&tasks[0]), None, task(&tasks[1]), None]);
    // The same ID of another tool.
    let others = of("opencode").await.expect("read");
    assert!(others.iter().all(|one| one.task.is_none()));
}

#[tokio::test]
async fn import_uses_the_terminal_name_of_a_stored_conversation() {
    let home = Home::new();
    let profile = crate::profile::resolve(&[], "pi").expect("builtin");
    let mut talk = PastTalk {
        id: "terminal-name".into(),
        title: "제목".into(),
        folder: home.work.clone(),
        updated_ms: None,
    };
    let new = taken(
        &profile,
        "pi",
        &home.work,
        None,
        talk.clone(),
        (vec![], false),
    )
    .expect("taken");
    let saved = home
        .f
        .svc
        .store_import(new, "one".into(), "hash".into())
        .await
        .expect("saved");
    talk.id = json!({"id":"terminal-name","folder":home.work,"file":"/a"}).to_string();
    let named = home
        .f
        .svc
        .db
        .read(move |tx| candidates(tx, "pi", vec![talk]))
        .await
        .expect("page");
    assert_eq!(named[0].task.as_ref().expect("known").id, saved.task.id);
}
