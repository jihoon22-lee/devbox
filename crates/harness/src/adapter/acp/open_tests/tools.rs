//! What the two tools answer before and around an opening.

use super::*;
use crate::adapter::{antigravity, opencode};
use crate::model::{Applies, SettingKey};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn recalled(family: Family, mut open: Open) -> Open {
    let place = Place {
        folder: Path::new(WORK),
        home: Path::new("/nowhere"),
        var: &|_| None,
        command: "tool",
    };
    tool(family).recall(&mut open, &place).expect("recall");
    open
}

#[test]
fn what_was_not_confirmed_stays_so() {
    for (family, part) in [
        (Family::OpenCode, TOOLS[0]),
        (Family::Antigravity, TOOLS[1]),
    ] {
        let unsettled = |used| Open {
            unsettled: vec!["i1".into()],
            ..resuming(used)
        };
        let open = recalled(family, unsettled(false));
        assert_eq!(open, resuming(true), "{family:?}");
        assert_eq!(recalled(family, resuming(false)), resuming(false));
        // Without a conversation there is nothing to count as used.
        let fresh = Open {
            unsettled: vec!["i1".into()],
            ..opening()
        };
        assert_eq!(recalled(family, fresh), opening());

        // Opened, it says nothing of `i1`.
        let mut talk = answered(part, open.clone());
        if talk.asked() == "session/list" {
            talk.reply(json!({"sessions": []}));
        }
        talk.reply(json!({}));
        assert_eq!(talk.events[0], opened("c1", "9.0.0"), "{family:?}");
        let said = format!("{:?}", talk.events);
        assert!(!said.contains("i1"), "{said}");

        let mut talk = answered(part, open);
        if talk.asked() == "session/list" {
            talk.reply(json!({"sessions": []}));
        }
        talk.error(-32603, "no");
        assert!(matches!(
            talk.failure(),
            OpenFailure::Tool { .. } | OpenFailure::Gone
        ));
        assert!(!talk.methods().contains(&"session/new"));
    }
}

#[test]
fn a_running_tool_reads_the_folder_again() {
    use FolderSettings::{NotAsked, Use, Without};
    let reads = |family, trust, permission: Option<&str>| {
        let mut open = Open { trust, ..opening() };
        open.settings.permission = permission.map(str::to_owned);
        tool(family).reads_folder_again(&open)
    };
    for trust in [Use, Without, NotAsked] {
        assert!(!reads(Family::OpenCode, trust, Some("ask")));
        assert_eq!(reads(Family::OpenCode, trust, None), trust != Without);
        for permission in [None, Some("default")] {
            assert!(reads(Family::Antigravity, trust, permission));
            assert!(!reads(Family::Codex, trust, permission));
        }
    }
}

#[test]
fn a_file_that_is_left_out_takes_no_choice_away() {
    let shown = [PathBuf::from("/w/opencode.json")];
    let values = |trust| {
        let choices = tool(Family::OpenCode).permissions(trust, &shown, "opencode");
        choices.into_iter().map(|c| c.value).collect::<Vec<_>>()
    };
    assert_eq!(values(FolderSettings::Without), ["ask"]);
    assert_eq!(values(FolderSettings::Use), [] as [&str; 0]);
}

#[test]
fn each_tool_tells_how_it_is_run() {
    let open = opening();
    let opencode = tool(Family::OpenCode);
    let antigravity = tool(Family::Antigravity);
    assert_eq!(opencode.arguments(&open), ["acp"]);
    assert_eq!(
        antigravity.arguments(&open),
        ["acp", "--process-per-session"]
    );
    for key in [
        SettingKey::Model,
        SettingKey::Effort,
        SettingKey::Permission,
    ] {
        let reopen = key == SettingKey::Permission;
        let expected = if reopen {
            Applies::Reopen
        } else {
            Applies::ByItself
        };
        assert_eq!(opencode.applies(key, None), expected);
        assert_eq!(antigravity.applies(key, None), Applies::ByItself);
    }
    let pty = Helper {
        name: "opencode-pty",
        children: false,
        work: None,
    };
    assert_eq!(opencode.helpers(), [pty]);
    assert_eq!(antigravity.helpers(), []);
    assert_eq!(opencode.resume_proven(), None);
    assert_eq!(antigravity.resume_proven(), None);
}

/// What the probe will ask of the two tools.
#[test]
fn each_tool_tells_what_a_conversation_leaves_out() {
    assert_eq!(opencode::MODELS_ARGUMENTS, ["models", "--standalone"]);
    assert_eq!(antigravity::MODELS_ARGUMENTS, ["models"]);
    assert_eq!(opencode::probe_limit(), Duration::from_secs(30));
    let words = [
        "--model=a",
        "--model",
        "b",
        "--sandbox",
        "--mode",
        "plan",
        "--add-dir=/x",
        "--dangerously-skip-permissions",
    ]
    .map(String::from);
    let left = |name: &str, rights| (name.to_owned(), rights);
    assert_eq!(
        antigravity::ignored(&words),
        [left("--model", false), left("--mode", true)]
    );
    assert_eq!(opencode::ignored(&words), []);
}

#[test]
fn the_common_part_names_no_tool() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/adapter/acp");
    let mut read = 0;
    for entry in std::fs::read_dir(folder).expect("the folder") {
        let path = entry.expect("an entry").path();
        let name = path.file_stem().and_then(|name| name.to_str());
        let name = name.expect("a name");
        let test = name.ends_with("_tests") || name == "plain" || name == "replay";
        if path.is_dir() || test {
            continue;
        }
        let text = std::fs::read_to_string(&path)
            .expect("a file")
            .to_lowercase();
        for tool in ["opencode", "antigravity", "agy", "gemini"] {
            assert!(!text.contains(tool), "{name} names {tool}");
        }
        read += 1;
    }
    assert!(read >= 4, "{read}");
}
