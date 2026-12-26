//! The folders of a tool the user registered.

use super::test_fixture::Fixture;
use super::trust::{ToOpen, end_question, stop_for_trust};
use super::trust_tests::*;
use super::wire::TrustChoice;
use crate::{model::AgentsError, state::AgentState};
use devbox_harness::adapter::{Family, FolderSettings};
use devbox_protocol::Fail;

fn texts(acp: &[&str]) -> Vec<String> {
    acp.iter().map(ToString::to_string).collect()
}

#[tokio::test]
async fn a_registered_tool_is_asked_about_once_in_every_folder() {
    let here = Here::new();
    for folder in ["w", "other"] {
        here.write(&format!("{folder}/README.md"), "");
    }
    let (work, other) = (here.at("w"), here.at("other"));
    let acp = texts(&["goose", "acp"]);
    let open = |profile, folder| ToOpen {
        profile,
        acp: Some(&acp),
        ..to_open(Family::Registered, folder, folder, "goose")
    };
    // Not a file of the folder is known to matter, and none is named.
    let question = asks(here.ask(open("goose", &work), None, false).await);
    assert_eq!(question.folder, work.display().to_string());
    assert_eq!((question.files.len(), question.more), (0, 0));
    assert!(!question.without);
    let note = "Devbox는 이 도구가 폴더의 어떤 설정을 쓰는지 모릅니다. 믿는 폴더에서만 쓰세요.";
    assert_eq!(question.note.as_deref(), Some(note));
    let without = answer(&question, TrustChoice::Without);
    let refused = here.ask(open("goose", &work), without, false).await;
    let invalid = |asked: &Asked| matches!(asked, Err(Fail::Domain(AgentsError::InvalidInput)));
    assert!(invalid(&refused), "{refused:?}");

    let used = (FolderSettings::Use, vec![]);
    let given = answer(&question, TrustChoice::Use);
    let first = ready(here.ask(open("goose", &work), given, false).await);
    assert_eq!(first, used);
    here.write("w/.goosehints", "new");
    assert_eq!(
        ready(here.ask(open("goose", &work), None, false).await),
        used
    );
    asks(here.ask(open("goose", &other), None, false).await);
    // The answer is for this tool: a profile named like a known one shares nothing with it.
    asks(here.ask(open("claude", &work), None, false).await);
    assert_eq!(here.rows().await.len(), 1);
}

/// [바꾸기] is the only way to say no to a tool that cannot be opened in another way.
#[tokio::test]
async fn asking_again_takes_the_answer_back() {
    let here = Here::new();
    here.write("w/README.md", "");
    let work = here.at("w");
    let acp = texts(&["goose", "acp"]);
    let open = || ToOpen {
        profile: "goose",
        acp: Some(&acp),
        ..to_open(Family::Registered, &work, &work, "goose")
    };
    let question = asks(here.ask(open(), None, false).await);
    let given = || answer(&question, TrustChoice::Use);
    ready(here.ask(open(), given(), false).await);
    let again = asks(here.ask(open(), None, true).await);
    assert_eq!(again.digest, question.digest);
    // Also when nothing is answered now.
    assert!(here.rows().await.is_empty());
    asks(here.ask(open(), None, false).await);
    // A yes counts from then on as the first one did.
    ready(here.ask(open(), given(), true).await);
    ready(here.ask(open(), None, false).await);
}

#[tokio::test]
async fn asking_again_withdraws_every_command_of_just_that_profile_and_folder() {
    let here = Here::new();
    for folder in ["w", "other"] {
        here.write(&format!("{folder}/README.md"), "");
    }
    let (work, other) = (here.at("w"), here.at("other"));
    let first = texts(&["goose", "a"]);
    let second = texts(&["goose", "b"]);
    let open = |profile, acp, folder| ToOpen {
        profile,
        acp: Some(acp),
        ..to_open(Family::Registered, folder, folder, "goose")
    };
    let a = || open("goose", &first, &work);
    let b = || open("goose", &second, &work);
    let neighbour = || open("goose2", &first, &work);
    let elsewhere = || open("goose", &first, &other);
    for (profile, acp, folder) in [
        ("goose2", &first, &work),
        ("goose", &first, &other),
        ("goose", &first, &work),
        ("goose", &second, &work),
    ] {
        let target = || open(profile, acp, folder);
        let question = asks(here.ask(target(), None, false).await);
        let yes = answer(&question, TrustChoice::Use);
        ready(here.ask(target(), yes, false).await);
    }
    // Reattach after changing A to B, press [바꾸기], then cancel without answering.
    asks(here.ask(b(), None, true).await);
    asks(here.ask(a(), None, false).await);
    asks(here.ask(b(), None, false).await);
    ready(here.ask(neighbour(), None, false).await);
    ready(here.ask(elsewhere(), None, false).await);
    assert_eq!(here.rows().await.len(), 2);
}

#[tokio::test]
async fn another_command_in_the_profile_is_asked_about_again() {
    let here = Here::new();
    for folder in ["w", "other"] {
        here.write(&format!("{folder}/README.md"), "");
    }
    let folders = [here.at("w"), here.at("other")];
    let first = texts(&["goose", "acp", "--key=s3cret-value"]);
    fn open<'a>(acp: &'a [String], folder: &'a std::path::Path) -> ToOpen<'a> {
        ToOpen {
            profile: "goose",
            acp: Some(acp),
            ..to_open(Family::Registered, folder, folder, "goose")
        }
    }
    let mut asked = Vec::new();
    for folder in &folders {
        let question = asks(here.ask(open(&first, folder), None, false).await);
        let given = answer(&question, TrustChoice::Use);
        ready(here.ask(open(&first, folder), given, false).await);
        asked.push(question);
    }
    for acp in [
        &["goose", "acp"][..],
        &["goose", "acp --key=s3cret-value"],
        &["goose", "acp", "--key=s3cret-value", ""],
        &["/opt/other", "acp", "--key=s3cret-value"],
    ] {
        let acp = texts(acp);
        for (folder, asked) in folders.iter().zip(&asked) {
            let question = asks(here.ask(open(&acp, folder), None, false).await);
            // What was answered about the earlier command is not taken for this one.
            assert_ne!(question.digest, asked.digest, "{acp:?}");
            let stale = answer(asked, TrustChoice::Use);
            asks(here.ask(open(&acp, folder), stale, false).await);
        }
    }
    // Written back, it is the tool that was answered for.
    ready(here.ask(open(&first, &folders[0]), None, false).await);
    for [tool, _, _, _, files] in here.rows().await {
        assert!(tool.starts_with("registered:goose:"), "{tool}");
        for text in &first[1..] {
            assert!(!format!("{tool}{files}").contains(text), "{tool}");
        }
    }
}

#[tokio::test]
async fn the_alert_speaks_of_the_folder_and_not_of_settings() {
    let f = Fixture::new();
    f.chat("a", AgentState::Idle).await;
    let (told, left) = f
        .write("a", |_, chat, task| {
            chat.record.tool = "registered:goose".into();
            stop_for_trust(chat, task, 5);
            let told = task.attention.clone().map(|told| told.message);
            end_question(task);
            Ok((told, task.attention.is_some()))
        })
        .await;
    let words = "이 폴더에서 이 도구를 쓸지 확인해야 이어 갑니다";
    assert_eq!((told.as_deref(), left), (Some(words), false));
}

#[tokio::test]
async fn a_registered_npx_command_warns_about_local_programs_and_binds_each_argument() {
    let here = Here::new();
    here.write("w/README.md", "");
    let folder = here.at("w");
    for program in ["npx", "/opt/bin/npx"] {
        let first = texts(&[program, "one tool"]);
        let other = texts(&[program, "one", "tool"]);
        let open = |acp| ToOpen {
            profile: "mine",
            acp: Some(acp),
            ..to_open(Family::Registered, &folder, &folder, "terminal")
        };
        let question = asks(here.ask(open(&first), None, false).await);
        assert!(
            question
                .note
                .as_deref()
                .expect("npx warning")
                .contains("작업 폴더에 같은 이름의 프로그램이 있으면 그것이 실행됩니다")
        );
        let given = answer(&question, TrustChoice::Use);
        ready(here.ask(open(&first), given, false).await);
        asks(here.ask(open(&other), None, false).await);
    }
}

#[tokio::test]
async fn review_registered_consent_carries_the_hashed_arguments_on_reopen() {
    let here = Here::new();
    here.write("w/README.md", "");
    let folder = here.at("w");
    let acp = texts(&["goose", "a  b", "", r#"a"b"#, "x\u{202e}"]);
    for again in [false, true] {
        let open = ToOpen {
            profile: "goose",
            acp: Some(&acp),
            ..to_open(Family::Registered, &folder, &folder, "terminal")
        };
        let error = here
            .ask(open, None, again)
            .await
            .expect("folder")
            .used()
            .expect_err("consent required");
        let reply = serde_json::to_value(error).expect("consent detail");
        assert_eq!(reply["detail"]["acp"], serde_json::json!(acp));
    }
}
