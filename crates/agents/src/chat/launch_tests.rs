use super::apply::{Change, apply};
use super::apply_fixture::event;
use super::launch::{
    CallError, LaunchError, call_tool, ends_elsewhere, open_of, opened_with, raise_generation,
    recalled, unusable,
};
use super::model::*;
use super::test_fixture::Fixture;
use super::write::ChatWrite;
use crate::state::AgentState;
use devbox_harness::{
    adapter::{self, *},
    model::{
        Applies, ChosenSettings, PermissionChoice, ReportedPermission, ReportedSettings, SettingKey,
    },
};
use std::{io, path::PathBuf};
use tokio::time::{Duration, Instant};

/// The adapter tells a settings file that it cannot read from everything else by the kind alone.
#[test]
fn a_settings_file_that_cannot_be_read_is_told() {
    let text = |kind| match LaunchError::no_variables(kind).failure() {
        ChatFailure::Start { text } => text,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        text(io::ErrorKind::InvalidData),
        "도구의 설정 파일을 읽지 못해 시작하지 않았습니다. 설정 파일의 형식과 읽기 권한을 확인해 보세요."
    );
    assert_eq!(
        text(io::ErrorKind::InvalidInput),
        "도구에 줄 환경 변수를 만들지 못했습니다."
    );
}

fn synthetic() -> &'static dyn Tool {
    adapter::tool(Family::Synthetic)
}

/// The scripted tool with a `recall` that panics halfway.
struct Panicking;

impl Tool for Panicking {
    fn features(&self) -> ChatFeatures {
        synthetic().features()
    }
    fn recall(&self, open: &mut Open, _place: &Place<'_>) -> io::Result<()> {
        open.conversation = Some(Conversation {
            id: "half".into(),
            used: true,
        });
        panic!("half read")
    }
    fn arguments(&self, open: &Open) -> Vec<String> {
        synthetic().arguments(open)
    }
    fn trust_files(&self, place: &Place<'_>) -> io::Result<TrustFiles> {
        synthetic().trust_files(place)
    }
    fn permissions(
        &self,
        trust: FolderSettings,
        shown: &[PathBuf],
        command: &str,
    ) -> Vec<PermissionChoice> {
        synthetic().permissions(trust, shown, command)
    }
    fn applies(&self, key: SettingKey, value: Option<&str>) -> Applies {
        synthetic().applies(key, value)
    }
    fn resume_proven(&self) -> Option<&'static str> {
        None
    }
    fn open(&self, open: Open) -> Box<dyn Adapter> {
        synthetic().open(open)
    }
    fn load(&self, saved: &Saved) -> Option<Box<dyn Adapter>> {
        synthetic().load(saved)
    }
    fn support(&self) -> &'static [(SupportItem, Support)] {
        synthetic().support()
    }
    fn probe(&self, client: &str) -> (Vec<String>, Box<dyn Probe>) {
        synthetic().probe(client)
    }
    fn ignored(&self, words: &[String]) -> Vec<IgnoredOption> {
        synthetic().ignored(words)
    }
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(10)
}

#[tokio::test]
async fn a_panicking_recall_leaves_the_values_as_they_were() {
    let open = Open {
        conversation: Some(Conversation {
            id: "kept".into(),
            used: true,
        }),
        settings: ChosenSettings {
            permission: Some("narrow".into()),
            ..Default::default()
        },
        unsettled: vec!["i1".into()],
        ..Default::default()
    };
    let (used, kind) = recalled(
        soon(),
        &Panicking,
        open.clone(),
        "/work".into(),
        "/home".into(),
        "tool".into(),
    )
    .await
    .expect("the call ended");
    assert_eq!(
        used,
        Open {
            unsettled: vec![],
            ..open
        }
    );
    assert_eq!(kind.as_deref(), Some("panic"));
}

/// An instruction that was never confirmed may be in the conversation, and still may when the
/// user has decided about it.
#[tokio::test]
async fn a_conversation_that_may_have_been_used_stays_so() {
    for family in [Family::OpenCode, Family::Antigravity] {
        let mut record = ChatRecord {
            conversation: Some(Conversation {
                id: "c".into(),
                used: false,
            }),
            ..Default::default()
        };
        for (unsettled, used) in [(None, false), (Some("i1"), true), (None, true)] {
            let open = Open {
                conversation: record.conversation.clone(),
                unsettled: unsettled.into_iter().map(str::to_owned).collect(),
                ..Default::default()
            };
            let paths = ("/work".into(), "/home".into());
            let tool = adapter::tool(family);
            let looked = recalled(soon(), tool, open, paths.0, paths.1, "tool".into()).await;
            opened_with(&mut record, looked.expect("the call ended").0);
            let kept = record.conversation.as_ref().expect("a conversation");
            assert_eq!(kept.used, used, "{family:?} {unsettled:?}");
        }
    }
}

#[tokio::test]
async fn a_call_that_never_returns_ends_at_the_limit() {
    let (_keep, never) = std::sync::mpsc::channel::<()>();
    let started = Instant::now();
    let ended = call_tool(started + Duration::from_millis(100), move || never.recv()).await;
    assert_eq!(ended.map(|_| ()), Err(CallError::Late));
    assert!(started.elapsed() < Duration::from_secs(1));
}

/// Raises the generation of a conversation that told both, then applies `changes` to it.
async fn reported_after(f: &Fixture, id: &str, changes: Vec<Change>) -> ReportedSettings {
    f.chat(id, AgentState::Idle).await;
    f.write(id, |_, chat, _| {
        chat.record.reported = ReportedSettings {
            model: Some("m1".into()),
            effort: None,
            permission: Some(ReportedPermission {
                value: Some("wide".into()),
                detail: "wide".into(),
            }),
        };
        raise_generation(chat, "/work".into(), "fresh".into());
        Ok(())
    })
    .await;
    let written = f
        .svc
        .chat_write(id, 2, move |tx, chat, task| apply(tx, chat, task, changes))
        .await
        .expect("apply");
    assert!(matches!(written, ChatWrite::Done(())));
    let row = f.row(id).await;
    assert_eq!(row.record.process, ChatProcess::On);
    row.record.reported
}

fn opened() -> Change {
    event(Event::Opened {
        conversation: "c".into(),
        version: None,
        replaced: false,
    })
}

#[tokio::test]
async fn a_new_generation_has_no_work_and_no_stop_of_the_old_one() {
    let f = Fixture::new();
    f.chat("a", AgentState::Idle).await;
    f.write("a", |_, chat, _| {
        chat.record.work = Some(vec![ChatWork {
            can_cancel: None,
            subagent: false,
            id: "w".into(),
            command: "sleep".into(),
            turn: None,
            process: true,
        }]);
        chat.record.stopping = Some(1);
        chat.record.interrupting = true;
        chat.record.stop_answers = vec!["r".into()];
        raise_generation(chat, "/work".into(), "fresh".into());
        assert_eq!((&chat.record.work, chat.record.stopping), (&None, None));
        assert!(!chat.record.interrupting && chat.record.stop_answers.is_empty());
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_new_generation_forgets_the_old_permission() {
    let f = Fixture::new();
    let silent = event(Event::Reported(ReportedSettings::default()));
    let reported = reported_after(&f, "a", vec![opened(), silent]).await;
    assert_eq!(reported.permission, None);
    assert_eq!(reported.model.as_deref(), Some("m1"));

    let narrow = ReportedPermission {
        value: Some("narrow".into()),
        detail: "narrow".into(),
    };
    let told = event(Event::Reported(ReportedSettings {
        permission: Some(narrow.clone()),
        ..Default::default()
    }));
    let reported = reported_after(&f, "b", vec![told, opened()]).await;
    assert_eq!(reported.permission, Some(narrow));
}

/// A conversation's preparation logs this and nothing else of its error.
#[test]
fn the_code_of_a_failed_preparation_names_no_folder() {
    let error = crate::model::AgentsError::FolderInvalid {
        path: "/home/someone/secret".into(),
    };
    let failure = crate::prepare::PreparationFailure::Failed {
        error: Box::new(error.into()),
        launch_id: None,
    };
    assert_eq!(failure.code(), "agents.folder_invalid");
}

#[test]
fn arguments_that_would_not_reach_the_tool_are_seen() {
    let elsewhere = [
        "claude --x && true",
        "claude || true",
        "claude; true",
        "claude ;",
        "claude | tee log",
        "claude 2>&1 | tee log",
        "claude |& tee log",
        "claude &",
        "claude 2>&1&",
        "claude\ntrue",
        "claude\n",
        "claude # mine",
        "claude #",
        "claude && true # then claude",
        // The end only names the tool's folder.
        "claude; cd ~/src/claude",
        "claude | tee ~/logs/claude",
        "claude && \"$HOME/bin/other\"",
        "{ claude; }",
        "cd /x && codex",
        "cd ~/src && claude --x",
        "cd x && '/opt/my tools/claude'",
        "cd x && $HOME/bin/claude",
        "pushd dir; exec claude",
        "popd && env claude",
        "env -C dir claude",
        "/usr/bin/env --chdir=dir claude",
        "env --chd=dir claude",
        "exec env -Cdir claude",
        "npx --prefix dir claude",
        "wrapper -D dir claude",
        "claude --worktree other",
        "claude -wother",
        "claude --cwd=dir",
        "claude --c\\d dir",
        "claude $ARGS",
        ". ~/.nvm/nvm.sh; exec claude",
        "claude --x \"$(cat a; true)\" && true",
        "claude `a; b`",
        "claude --settings <(a | b)",
        "claude 'open && true",
        "claude 2>&1",
        "claude &>log",
        "claude >|log <&3",
    ];
    for command in elsewhere {
        assert!(ends_elsewhere(Family::Claude, command), "{command:?}");
    }
    let reaching = [
        "claude",
        "env A=1 /opt/claude --x",
        "my-wrapper --x",
        "claude --append-system-prompt 'a && b; c | d & e # f\ng'",
        "claude --append-system-prompt \"a && b; \\\"c | d & e # f\ng\"",
        "claude a\\&b a#b \\; \\# c",
        "claude --x \\\n --y",
        "claude --add-dir=\"./$MORE\"",
    ];
    for command in reaching {
        assert!(!ends_elsewhere(Family::Claude, command), "{command:?}");
    }
    for command in [
        "codex && true",
        "codex --cd ../dir",
        "codex -Cdir",
        "cd x && codex",
    ] {
        assert!(ends_elsewhere(Family::Codex, command), "{command}");
    }
    assert!(ends_elsewhere(Family::Synthetic, "cd dir; python3 tool.py"));
    assert!(ends_elsewhere(Family::Codex, "true && codex"));
    // The program, not the name in the store.
    for (family, program) in [(Family::Antigravity, "agy"), (Family::OpenCode, "opencode")] {
        let command = format!("cd x && {program}");
        assert!(ends_elsewhere(family, &command), "{command:?}");
        assert!(ends_elsewhere(family, &format!("{program} && true")));
    }
    assert!(ends_elsewhere(Family::Synthetic, "python3 tool.py && true"));
    assert!(!ends_elsewhere(Family::Synthetic, "python3 tool.py"));
}

#[test]
fn a_command_no_conversation_can_be_opened_with_says_why() {
    let why = |command: &str| unusable(Family::Omp, command);
    assert_eq!(why("omp --verbose"), None);
    let chained = why("./omp && true").expect("two reasons, and the first of them");
    assert_eq!(chained, super::launch::CHAINED);
    assert_eq!(why("./omp"), Some(chained));
    let misplaced = why("omp --extension ./mine.ts").expect("a reason");
    assert!(misplaced.contains("시작한 폴더"), "{misplaced}");
    assert_eq!(unusable(Family::Pi, "./pi"), Some(chained));
    let elsewhere = unusable(Family::Pi, "cd ~/src && pi").expect("a reason");
    assert_eq!(elsewhere, chained);
    assert_eq!(why("cd /srv/x && omp"), Some(elsewhere));
    assert_eq!(
        unusable(Family::Claude, "cd ~/src && claude"),
        Some(elsewhere)
    );
}

/// How the generation before was opened says nothing about the files that are there now.
#[tokio::test]
async fn a_new_generation_forgets_how_the_last_one_was_opened() {
    let f = Fixture::new();
    f.chat("a", AgentState::Idle).await;
    let opened = f
        .write("a", |_, chat, _| {
            chat.record.trust = Some(UsedTrust {
                settings: FolderSettings::Use,
                shown: vec!["/owned/work/.codex/config.toml".into()],
            });
            let before = open_of(chat, vec![], vec![]);
            raise_generation(chat, "/owned/work".into(), "f-2".into());
            Ok((before.trust, before.shown.len(), chat.record.trust.clone()))
        })
        .await;
    assert_eq!(opened, (FolderSettings::Use, 1, None));
}

#[test]
fn terminal_profiles_are_never_eligible_for_a_history_reader() {
    for (family, command) in [
        (Family::Codex, "codex --cd /elsewhere"),
        (Family::OpenCode, "opencode run"),
        (Family::OpenCode, "nice opencode"),
        (Family::OpenCode, "opencode --unknown"),
        (Family::Claude, "./claude"),
        (Family::Codex, "codex --model resume"),
    ] {
        assert!(!super::command::reader(family, command), "{command}");
    }
    for command in [
        "opencode",
        "env ACCOUNT=mine opencode",
        "ACCOUNT=$HOME/mine opencode",
    ] {
        assert!(
            super::command::reader(Family::OpenCode, command),
            "{command}"
        );
    }
}

#[test]
fn capabilities_and_chat_refuse_known_actions() {
    for (family, command) in [
        (Family::Codex, "other codex"),
        (Family::OpenCode, "opencode 'do something'"),
        (Family::Codex, "npx @openai/codex@latest --profile=exec"),
        (Family::OpenCode, "opencode run"),
        (Family::OpenCode, "npx opencode-ai@latest run"),
        (Family::OpenCode, "nice opencode run"),
        (Family::OpenCode, "true && opencode run"),
        (Family::OpenCode, "opencode --unknown run"),
        (Family::Codex, "env ACCOUNT=x codex exec"),
        (Family::Codex, "CODEX_HOME=$HOME/one codex exec"),
        (Family::Codex, "codex exec"),
        (Family::Codex, "npx @openai/codex@latest exec"),
        (Family::Codex, "npx -y @openai/codex@0.180.0 --model x e"),
        (Family::Codex, "npx codex@latest review"),
        (Family::Codex, "codex --model resume"),
        (Family::Codex, "codex apply"),
        (Family::Claude, "claude -p"),
        (
            Family::Claude,
            "npx @anthropic-ai/claude-code@latest --print",
        ),
        (Family::Claude, "npx @anthropic-ai/claude-code mcp"),
        (Family::Antigravity, "agy conversations"),
        (Family::Pi, "pi update"),
        (Family::Omp, "omp commit"),
    ] {
        assert!(unusable(family, command).is_some(), "{command}");
    }
}

#[test]
fn capabilities_and_chat_keep_account_profiles_and_options() {
    for (family, command) in [
        (Family::Claude, "claude --allowedTools Read"),
        (Family::Omp, "omp --approval-mode always-ask-cached"),
        (Family::OpenCode, "opencode --unknown"),
        (Family::Codex, "exec codex --unfamiliar its-value"),
        (Family::Codex, "codex --model model prompt"),
        (Family::Pi, "pi prompt"),
        (Family::Codex, "VAR=x codex"),
        (Family::Codex, "env VAR=x codex"),
        (Family::Codex, "nice codex --model x"),
        (Family::Codex, "codex --config model=x"),
        (Family::Antigravity, "nice agy --mode plan"),
        (Family::Pi, "pi --extension ./mine.ts"),
    ] {
        assert_eq!(unusable(family, command), None, "{command}");
    }
}
