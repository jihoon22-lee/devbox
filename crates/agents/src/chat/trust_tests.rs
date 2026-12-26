//! Which folders are asked about, and which answer counts for which files.

use super::model::*;
use super::test_fixture::Fixture;
use super::trust::{AskTrust, FolderId, ToOpen, Trust, stop_for_trust};
use super::wire::{TrustAnswer, TrustChoice};
use crate::{model::AgentsError, state::AgentState};
use devbox_harness::adapter::{Family, FolderSettings};
use devbox_protocol::Fail;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// A service, and folders apart from its home.
pub(super) struct Here {
    f: Fixture,
    root: PathBuf,
    _keep: TempDir,
}

pub(super) type Asked = Result<Trust, Fail<AgentsError>>;

impl Here {
    pub(super) fn new() -> Self {
        let keep = tempfile::tempdir().expect("folder");
        Self {
            f: Fixture::new(),
            root: fs::canonicalize(keep.path()).expect("real path"),
            _keep: keep,
        }
    }

    pub(super) fn write(&self, file: &str, text: &str) -> PathBuf {
        let path = self.root.join(file);
        fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        fs::write(&path, text).expect("file");
        path
    }

    pub(super) fn at(&self, folder: &str) -> PathBuf {
        self.root.join(folder)
    }

    /// A tool opened in `work`, whose answer is stored for `owner`.
    async fn apart(&self, work: &str, owner: &str, answer: Option<TrustAnswer>) -> Asked {
        let (work, owner) = (self.at(work), self.at(owner));
        self.ask(codex(&work, &owner), answer, false).await
    }

    async fn look(&self, folder: &str, answer: Option<TrustAnswer>) -> Asked {
        self.apart(folder, folder, answer).await
    }

    pub(super) async fn ask(
        &self,
        open: ToOpen<'_>,
        answer: Option<TrustAnswer>,
        again: bool,
    ) -> Asked {
        self.f.svc.folder_trust(open, answer, again).await
    }

    /// Answers the question about `folder` and returns the files the tool is opened with.
    async fn answered(&self, folder: &str, choice: TrustChoice) -> Vec<PathBuf> {
        let question = asks(self.look(folder, None).await);
        ready(self.look(folder, answer(&question, choice)).await).1
    }

    /// `(tool, path, inode, answer, files)` of every stored answer.
    pub(super) async fn rows(&self) -> Vec<[String; 5]> {
        self.f
            .svc
            .db
            .read(|tx| {
                tx.prepare("SELECT tool,path,inode,answer,files FROM agents_folder_trust ORDER BY tool,path")?
                    .query_map([], |row| {
                        Ok([row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?])
                    })?
                    .collect()
            })
            .await
            .expect("rows")
    }

    /// As if the stored answers had been given for the folder `id` names.
    async fn stored_for(&self, id: String) {
        let changed = self
            .f
            .svc
            .db
            .write(move |tx| tx.execute("UPDATE agents_folder_trust SET inode=?1", [id]))
            .await
            .expect("change")
            .0;
        assert_eq!(changed, 1);
    }
}

pub(super) fn to_open<'a>(
    family: Family,
    work: &'a Path,
    owner: &'a Path,
    command: &'a str,
) -> ToOpen<'a> {
    ToOpen {
        location: crate::TaskLocation::Directory,
        family,
        profile: "mine",
        acp: None,
        work,
        owner,
        command,
        permission: None,
    }
}

fn codex<'a>(work: &'a Path, owner: &'a Path) -> ToOpen<'a> {
    to_open(Family::Codex, work, owner, "codex")
}

pub(super) fn answer(question: &AskTrust, answer: TrustChoice) -> Option<TrustAnswer> {
    Some(TrustAnswer {
        digest: question.digest.clone(),
        answer,
    })
}

#[track_caller]
pub(super) fn asks(asked: Asked) -> AskTrust {
    match asked.expect("looked") {
        Trust::Ask(question) => question,
        other => panic!("not asked: {other:?}"),
    }
}

#[track_caller]
pub(super) fn ready(asked: Asked) -> (FolderSettings, Vec<PathBuf>) {
    match asked.expect("looked") {
        Trust::Ready {
            settings, shown, ..
        } => (settings, shown),
        other => panic!("not ready: {other:?}"),
    }
}

#[tokio::test]
async fn a_folder_without_settings_files_is_not_asked_about() {
    let here = Here::new();
    here.write("w/README.md", "");
    let none = (FolderSettings::NotAsked, vec![]);
    assert_eq!(ready(here.look("w", None).await), none);
    // Also when an answer comes along: the files it was about are gone.
    let stale = Some(TrustAnswer {
        digest: "old".into(),
        answer: TrustChoice::Use,
    });
    assert_eq!(ready(here.look("w", stale).await), none);
    assert!(here.rows().await.is_empty());
}

#[tokio::test]
async fn use_counts_until_there_is_a_new_file() {
    let here = Here::new();
    let config = here.write("w/.codex/config.toml", "");
    let hooks = here.write("w/.codex/hooks.json", "{}");
    let question = asks(here.look("w", None).await);
    assert_eq!(question.folder, here.at("w").display().to_string());
    assert_eq!(question.files, [".codex/config.toml", ".codex/hooks.json"]);
    assert_eq!((question.more, question.without), (0, true));
    assert!(here.rows().await.is_empty(), "a question is not remembered");

    let shown = here.answered("w", TrustChoice::Use).await;
    assert_eq!(shown, [config.clone(), hooks.clone()]);
    // The folder is trusted, not its contents.
    fs::write(&hooks, r#"{"hooks":{}}"#).expect("change");
    let used = (FolderSettings::Use, vec![config.clone(), hooks.clone()]);
    assert_eq!(ready(here.look("w", None).await), used);
    fs::remove_file(&hooks).expect("remove");
    let fewer = (FolderSettings::Use, vec![config]);
    assert_eq!(ready(here.look("w", None).await), fewer);

    here.write("w/.codex/rules/x.rules", "");
    let question = asks(here.look("w", None).await);
    assert_eq!(
        question.files,
        [".codex/config.toml", ".codex/rules/x.rules"]
    );
}

#[tokio::test]
async fn without_is_not_asked_about_again() {
    let here = Here::new();
    let config = here.write("w/.codex/config.toml", "");
    here.answered("w", TrustChoice::Without).await;
    let hooks = here.write("w/.codex/hooks.json", "{}");
    let without = (FolderSettings::Without, vec![config, hooks]);
    assert_eq!(ready(here.look("w", None).await), without);
    // Unless the user wants to change the answer.
    let folder = here.at("w");
    let question = asks(here.ask(codex(&folder, &folder), None, true).await);
    let changed = answer(&question, TrustChoice::Use);
    let used = ready(here.ask(codex(&folder, &folder), changed, true).await);
    assert_eq!(used.0, FolderSettings::Use);
    assert_eq!(ready(here.look("w", None).await).0, FolderSettings::Use);
}

#[tokio::test]
async fn an_answer_to_other_files_asks_again() {
    let here = Here::new();
    here.write("w/.codex/config.toml", "");
    let question = asks(here.look("w", None).await);
    here.write("w/.codex/hooks.json", "{}");
    for choice in [TrustChoice::Use, TrustChoice::Without] {
        let asked = asks(here.look("w", answer(&question, choice)).await);
        assert_eq!(asked.files, [".codex/config.toml", ".codex/hooks.json"]);
        assert_ne!(asked.digest, question.digest);
    }
    assert!(here.rows().await.is_empty());
}

#[tokio::test]
async fn a_tool_that_cannot_leave_the_files_out_takes_no_without() {
    let here = Here::new();
    here.write("w/.synthetic/config.json", "{}");
    let folder = here.at("w");
    let fixed = || to_open(Family::Synthetic, &folder, &folder, "tool --fixed");
    let free = || to_open(Family::Synthetic, &folder, &folder, "tool");
    let question = asks(here.ask(fixed(), None, false).await);
    assert!(!question.without);
    let refused = here
        .ask(fixed(), answer(&question, TrustChoice::Without), false)
        .await;
    assert!(
        matches!(refused, Err(Fail::Domain(AgentsError::InvalidInput))),
        "{refused:?}"
    );
    assert!(here.rows().await.is_empty());

    // The command was changed after the answer.
    let without = answer(&question, TrustChoice::Without);
    let opened = ready(here.ask(free(), without, false).await);
    assert_eq!(opened.0, FolderSettings::Without);
    assert!(!asks(here.ask(fixed(), None, false).await).without);
}

#[tokio::test]
async fn only_the_same_folder_keeps_its_answer() {
    let here = Here::new();
    here.write("w/.codex/config.toml", "");
    here.answered("w", TrustChoice::Use).await;
    let id = FolderId::of(&here.at("w")).expect("folder");
    assert_eq!(here.rows().await[0][2], id.to_string());
    ready(here.look("w", None).await);

    // Another folder that got the number of a removed one.
    here.stored_for(format!("{}-1.000000000", id.inode)).await;
    asks(here.look("w", None).await);
    here.stored_for(id.inode.to_string()).await;
    let known = id.created.is_some();
    let asked = matches!(here.look("w", None).await, Ok(Trust::Ask(_)));
    assert_eq!(asked, known);
    here.stored_for(id.to_string()).await;
    ready(here.look("w", None).await);

    // Its new path has no answer, and a new folder at the old one is another.
    fs::rename(here.at("w"), here.at("moved")).expect("move");
    asks(here.look("moved", None).await);
    here.write("w/.codex/config.toml", "");
    asks(here.look("w", None).await);
}

#[test]
fn a_folder_is_named_by_its_number_and_the_time_it_was_made() {
    let made = std::time::UNIX_EPOCH + std::time::Duration::new(12, 34);
    let id = |inode, created| FolderId { inode, created };
    assert_eq!(id(7, Some(made)).to_string(), "7-12.000000034");
    // Where the time cannot be read, the number alone has to do.
    assert_eq!(id(7, None).to_string(), "7");
    assert_eq!(id(7, None), id(7, None));
    assert_ne!(id(7, None), id(8, None));
}

#[tokio::test]
async fn a_link_uses_the_answer_of_the_real_folder() {
    let here = Here::new();
    let config = here.write("w/.codex/config.toml", "");
    here.answered("w", TrustChoice::Use).await;
    std::os::unix::fs::symlink(here.at("w"), here.at("link")).expect("link");
    let used = (FolderSettings::Use, vec![config]);
    assert_eq!(ready(here.look("link", None).await), used);
}

#[tokio::test]
async fn the_answer_of_another_tool_does_not_count() {
    let here = Here::new();
    here.write("w/.codex/config.toml", "");
    here.answered("w", TrustChoice::Without).await;
    here.write("w/.synthetic/config.json", "{}");
    let folder = here.at("w");
    let other = to_open(Family::Synthetic, &folder, &folder, "tool");
    let question = asks(here.ask(other, None, false).await);
    assert_eq!(question.files, [".synthetic/config.json"]);
}

#[tokio::test]
async fn a_name_that_hides_its_letters_is_written_out() {
    let here = Here::new();
    here.write("w\u{202e}/.codex/rules/\u{202e}x.rules", "");
    let question = asks(here.look("w\u{202e}", None).await);
    assert_eq!(question.files, [r".codex/rules/\u{202e}x.rules"]);
    assert!(question.folder.ends_with(r"/w\u{202e}"), "{question:?}");
    here.answered("w\u{202e}", TrustChoice::Use).await;
    let [_, path, _, _, files] = &here.rows().await[0];
    assert!(path.ends_with("/w\u{202e}"), "{path:?}");
    assert_eq!(files, "[\".codex/rules/\u{202e}x.rules\"]");
}

/// The files of a linked worktree `w` of `main`.
fn linked(here: &Here) {
    here.write("main/.git/HEAD", "ref: refs/heads/main\n");
    here.write("main/.git/worktrees/w/HEAD", "ref: refs/heads/w\n");
    here.write("main/.git/worktrees/w/commondir", "../..\n");
    let gitdir = here.at("main/.git/worktrees/w");
    here.write("w/.git", &format!("gitdir: {}\n", gitdir.display()));
}

#[tokio::test]
async fn a_linked_worktree_uses_the_answer_of_its_project() {
    let here = Here::new();
    linked(&here);
    let hooks = here.write("main/.codex/hooks.json", "{}");
    here.write("main/.codex/config.toml", "");
    here.answered("main", TrustChoice::Use).await;
    // The hooks run from the main checkout, as the user was shown.
    let config = here.write("w/.codex/config.toml", "");
    let (settings, shown) = ready(here.apart("w", "main", None).await);
    assert_eq!(settings, FolderSettings::Use);
    assert!(shown.contains(&hooks) && shown.contains(&config));

    here.write("w/.codex/rules/x.rules", "");
    let question = asks(here.apart("w", "main", None).await);
    assert_eq!(
        question.files,
        [
            ".codex/config.toml",
            ".codex/hooks.json",
            ".codex/rules/x.rules"
        ]
    );
    // The new answer keeps what the project's folder was shown with.
    fs::remove_file(here.at("w/.codex/rules/x.rules")).expect("remove");
    here.write("w/.codex/rules/y.rules", "");
    fs::remove_file(&hooks).expect("remove");
    let question = asks(here.apart("w", "main", None).await);
    let used = answer(&question, TrustChoice::Use);
    ready(here.apart("w", "main", used).await);
    here.write("main/.codex/hooks.json", "{}");
    ready(here.look("main", None).await);
    ready(here.apart("w", "main", None).await);
}

#[tokio::test]
async fn a_file_of_the_main_checkout_that_appeared_asks_again() {
    for choice in [TrustChoice::Use, TrustChoice::Without] {
        let here = Here::new();
        linked(&here);
        here.write("w/.codex/hooks.json", "{}");
        here.write("w/a/.codex/hooks.json", "{}");
        let top = here.write("main/.codex/config.toml", "");
        let question = asks(here.look("w/a", None).await);
        let above = here.at("w/.codex/hooks.json");
        let mut files = vec![
            ".codex/hooks.json".to_owned(),
            above.display().to_string(),
            top.display().to_string(),
        ];
        files.sort();
        assert_eq!(question.files, files);
        ready(here.look("w/a", answer(&question, choice)).await);

        let below = here.write("main/a/.codex/config.toml", "");
        let now = here.look("w/a", None).await;
        if choice == TrustChoice::Without {
            assert_eq!(ready(now).0, FolderSettings::Without);
            continue;
        }
        files.push(below.display().to_string());
        files.sort();
        assert_eq!(asks(now).files, files);
    }
}

#[tokio::test]
async fn every_file_counts_also_when_it_is_not_named() {
    let here = Here::new();
    for number in 0..51 {
        here.write(&format!("w/.codex/rules/{number:02}.rules"), "");
    }
    let question = asks(here.look("w", None).await);
    assert_eq!((question.files.len(), question.more), (50, 1));
    assert_eq!(question.files[49], ".codex/rules/49.rules");
    let last = here.at("w/.codex/rules/50.rules");
    fs::rename(last, here.at("w/.codex/rules/51.rules")).expect("rename");
    let renamed = asks(here.look("w", None).await);
    assert_eq!(renamed.files, question.files);
    assert_ne!(renamed.digest, question.digest);
}

#[tokio::test]
async fn a_folder_of_its_own_answers_for_itself_and_shares_what_is_above() {
    let here = Here::new();
    here.write("top/.git/HEAD", "ref: refs/heads/main\n");
    let above = here.write("top/.codex/config.toml", "");
    fs::create_dir_all(here.at("top/work/one")).expect("folder");
    fs::create_dir_all(here.at("top/work/two")).expect("folder");
    // Before there is a folder of the task, the one they are made in stands for it.
    let question = asks(here.look("top/work", None).await);
    assert_eq!(question.files, [above.display().to_string()]);
    ready(
        here.look("top/work", answer(&question, TrustChoice::Use))
            .await,
    );
    for task in ["top/work/one", "top/work/two"] {
        let used = (FolderSettings::Use, vec![above.clone()]);
        assert_eq!(ready(here.apart(task, "top/work", None).await), used);
    }

    here.write("top/work/one/.codex/hooks.json", "{}");
    let question = asks(here.apart("top/work/one", "top/work", None).await);
    let own = "one/.codex/hooks.json".to_owned();
    assert!(question.files.contains(&own), "{question:?}");
    let used = answer(&question, TrustChoice::Use);
    ready(here.apart("top/work/one", "top/work", used).await);
    here.write("top/work/two/.codex/hooks.json", "{}");
    asks(here.apart("top/work/two", "top/work", None).await);
    ready(here.apart("top/work/one", "top/work", None).await);
}

#[tokio::test]
async fn a_permission_that_would_not_hold_stores_nothing() {
    let here = Here::new();
    fs::create_dir_all(here.at("w")).expect("folder");
    let folder = here.at("w");
    let open = |permission, command| ToOpen {
        permission,
        ..to_open(Family::Synthetic, &folder, &folder, command)
    };
    let narrow = || open(Some("narrow"), "tool");
    // A folder nobody has to be asked about is looked at too.
    ready(here.ask(narrow(), None, false).await);
    for other in [open(Some("none"), "tool"), open(Some("wide"), "a --fixed")] {
        let answer = here.ask(other, None, false).await;
        assert!(matches!(answer, Ok(Trust::NotKept)), "{answer:?}");
    }

    here.write("w/.synthetic/rights.json", "{}");
    let question = asks(here.ask(narrow(), None, false).await);
    let used = here
        .ask(narrow(), answer(&question, TrustChoice::Use), false)
        .await;
    assert!(matches!(used, Ok(Trust::NotKept)), "{used:?}");
    assert!(here.rows().await.is_empty());
    let without = answer(&question, TrustChoice::Without);
    let opened = ready(here.ask(narrow(), without, false).await);
    assert_eq!(opened.0, FolderSettings::Without);
    // The tool's own setting always fits.
    let question = asks(here.ask(open(None, "tool"), None, true).await);
    let used = answer(&question, TrustChoice::Use);
    let opened = ready(here.ask(open(None, "tool"), used, true).await);
    assert_eq!(opened.0, FolderSettings::Use);
    let stored = here.ask(narrow(), None, false).await;
    assert!(matches!(stored, Ok(Trust::NotKept)), "{stored:?}");
}

#[tokio::test]
async fn the_sentence_of_the_tool_goes_with_the_question() {
    let here = Here::new();
    here.write("w/.synthetic/config.json", "{}");
    let folder = here.at("w");
    let open = || to_open(Family::Synthetic, &folder, &folder, "tool");
    assert_eq!(asks(here.ask(open(), None, false).await).note, None);
    here.write("w/.synthetic/note.txt", "한 문장");
    let question = here.ask(open(), None, false).await.expect("looked");
    let Err(AgentsError::FolderTrust { note, files, .. }) = question.used() else {
        panic!("not refused");
    };
    assert_eq!(note.as_deref(), Some("한 문장"));
    assert_eq!(files, [".synthetic/config.json"]);
}

#[tokio::test]
async fn a_folder_that_cannot_be_read_is_refused() {
    use std::os::unix::ffi::OsStringExt;
    let here = Here::new();
    let closed = here.write("w/.codex/config.toml", "");
    let codex_folder = closed.parent().expect("folder").to_owned();
    // Nothing can be found in it, so nothing can be said about it.
    fs::remove_file(&closed).expect("remove");
    std::os::unix::fs::symlink(&closed, &closed).expect("a link to itself");
    let gone = here.at("gone");
    let odd = here
        .root
        .join(std::ffi::OsString::from_vec(vec![b'x', 0xff]));
    fs::create_dir_all(odd.join(".codex")).expect("folder");
    fs::write(odd.join(".codex/config.toml"), "").expect("file");
    let own = here.at("w");
    for folder in [&own, &gone, &odd] {
        let refused = here.ask(codex(folder, folder), None, false).await;
        assert!(
            matches!(
                refused,
                Err(Fail::Domain(AgentsError::FolderInvalid { .. }))
            ),
            "{refused:?}"
        );
    }
    fs::remove_dir_all(codex_folder).expect("clean");
}

#[tokio::test]
async fn an_opening_of_the_daemon_that_needs_an_answer_is_told_once() {
    use PauseReason::{Returned, Trust, User};
    // As for every other stop, only what came back gives way to a later reason.
    for (before, after) in [(None, Trust), (Some(Returned), Trust), (Some(User), User)] {
        let f = Fixture::new();
        f.chat("a", AgentState::Idle).await;
        let (seq, alert) = f
            .write("a", move |_, chat, task| {
                chat.record.paused = before;
                stop_for_trust(chat, task, 5);
                stop_for_trust(chat, task, 6);
                Ok((task.activity_seq, task.attention.clone()))
            })
            .await;
        assert_eq!(f.row("a").await.record.paused, Some(after), "{before:?}");
        let told = alert.map(|alert| (alert.kind, alert.message, alert.at_ms));
        let expected = (after == Trust).then(|| {
            let message = "폴더의 도구 설정을 확인해야 이어 갑니다";
            ("idle".to_owned(), message.to_owned(), 5)
        });
        assert_eq!((told, seq), (expected, u64::from(after == Trust)));
    }
}

#[tokio::test]
async fn a_new_file_in_a_quoted_added_folder_needs_a_new_answer() {
    let here = Here::new();
    here.write("w/readme", "");
    here.write("공유 폴더/.claude/commands/a.md", "");
    let folder = here.at("w");
    let open = || {
        to_open(
            Family::Claude,
            &folder,
            &folder,
            "claude  --add-dir '../공유 폴더'",
        )
    };
    let first = asks(here.ask(open(), None, false).await);
    ready(
        here.ask(open(), answer(&first, TrustChoice::Use), false)
            .await,
    );
    ready(here.ask(open(), None, false).await);
    let new = here.write(
        "공유 폴더/.claude/settings.json",
        r#"{"enabledPlugins":{}}"#,
    );
    let next = asks(here.ask(open(), None, false).await);
    assert!(next.files.contains(&new.display().to_string()));
    assert!(!next.without);
}

#[tokio::test]
async fn an_unresolved_folder_is_asked_about_each_time() {
    let here = Here::new();
    here.write("w/readme", "");
    let folder = here.at("w");
    let open = || {
        to_open(
            Family::Claude,
            &folder,
            &folder,
            r#"claude --add-dir="./$MORE""#,
        )
    };
    let first = asks(here.ask(open(), None, false).await);
    ready(
        here.ask(open(), answer(&first, TrustChoice::Use), false)
            .await,
    );
    assert!(here.rows().await.is_empty());
    let next = asks(here.ask(open(), None, false).await);
    assert!(next.note.expect("why").contains("확인할 수 없"));
    assert!(!next.without);
}

#[tokio::test]
async fn three_questions_are_each_asked_once() {
    let here = Here::new();
    let folder = here.at("w");
    here.write("w/.codex/config.toml", "");
    here.write("w/.claude/settings.json", "{}");
    here.write("w/.pi/settings.json", "{}");
    let next = async |given: Option<&TrustAnswer>| {
        let mut route = given.cloned().map(super::trust::Answers::new);
        for (family, command) in [
            (Family::Codex, "codex"),
            (Family::Claude, "claude"),
            (Family::Pi, "pi"),
        ] {
            let open = to_open(family, &folder, &folder, command);
            let trust = here
                .f
                .svc
                .trust_or_ask(open, route.as_mut())
                .await
                .expect("look");
            if let Trust::Ask(question) = trust {
                return Some(question);
            }
            assert!(matches!(
                trust,
                Trust::Ready {
                    settings: FolderSettings::Use,
                    ..
                }
            ));
        }
        if let Some(route) = route {
            route.finish().expect("answered a current question");
        }
        None
    };
    let first = next(None).await.expect("first");
    assert_eq!(first.files, [".codex/config.toml"]);
    let one = answer(&first, TrustChoice::Use);
    let second = next(one.as_ref()).await.expect("second");
    assert_eq!(second.files, [".claude/settings.json"]);
    let two = answer(&second, TrustChoice::Use);
    let third = next(two.as_ref()).await.expect("third");
    assert_eq!(third.files, [".pi/settings.json"]);
    let three = answer(&third, TrustChoice::Use);
    assert!(next(three.as_ref()).await.is_none());
    assert!(next(one.as_ref()).await.is_none());
    assert_eq!(here.rows().await.len(), 3);
}
