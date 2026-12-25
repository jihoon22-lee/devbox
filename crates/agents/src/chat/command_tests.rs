//! The two ways a tool is started.

use super::command::tool_line;
use crate::{
    command_path::{CommandSource, ResolvedCommand},
    profile::ToolProfile,
};
use devbox_harness::host::{self, start::ToolCommand};
use serde_json::{Value, json};

fn profile(more: Value) -> ToolProfile {
    let mut profile = json!({"id":"goose","label":"Goose","command":"goose --tui","hooks":"none"});
    for (key, value) in more.as_object().expect("keys") {
        profile[key] = value.clone();
    }
    serde_json::from_value(profile).expect("profile")
}

fn found(program: &str) -> Option<ResolvedCommand> {
    Some(ResolvedCommand {
        program: program.into(),
        source: CommandSource::ServicePath,
        version: None,
    })
}

#[test]
fn a_registered_tool_is_the_program_that_was_found_with_its_own_texts() {
    let ours = ["--ours".to_owned()];
    let acp = profile(json!({"acp": ["goose", "acp", "$HOME", "a b"]}));
    let line = tool_line(&acp, found("/opt/goose/bin/goose"), &ours);
    let own = ["acp", "$HOME", "a b", "--ours"].map(str::to_owned);
    let program = ToolCommand::Program("/opt/goose/bin/goose".into(), own.to_vec());
    assert_eq!(line.tool, program);
    // What it starts itself finds the programs beside it, as in a terminal.
    let path = line.path.expect("a path");
    assert!(path.starts_with("/opt/goose/bin:"), "{path}");

    // The command of the profile stays a line for the shell.
    let line = tool_line(&profile(json!({})), found("/opt/goose"), &["a b".into()]);
    assert_eq!(line.tool, "goose --tui 'a b'".into());
}

#[tokio::test]
async fn no_shell_reads_the_texts_of_a_program() {
    let texts = ["%s|", "$HOME", "*", "a  b", "$(id)", "; id", "~", ""];
    let mut acp = vec!["printf"];
    acp.extend(texts);
    let line = tool_line(&profile(json!({"acp": acp})), found("/usr/bin/printf"), &[]);
    let output = host::command(&line.tool).output().await.expect("printf");
    let printed = String::from_utf8(output.stdout).expect("text");
    assert_eq!(printed, format!("{}|", texts[1..].join("|")));
}

#[tokio::test]
async fn a_tool_is_told_of_no_folder_but_the_one_it_runs_in() {
    let folder = tempfile::tempdir().expect("folder");
    let folder = folder.path().canonicalize().expect("real path");
    let line = ToolCommand::from("printenv PWD".to_owned());
    let program = ToolCommand::Program("printenv".into(), vec!["PWD".into()]);
    // The shell says it anew. What a program inherited would be the daemon's.
    for (tool, said) in [
        (line, format!("{}\n", folder.display())),
        (program, String::new()),
    ] {
        let mut command = host::command(&tool);
        let set = command.as_std().get_envs().find(|(key, _)| *key == "PWD");
        assert_eq!(set.map(|(_, value)| value), Some(None), "{tool:?}");
        let output = command.current_dir(&folder).output().await.expect("ran");
        assert_eq!(String::from_utf8(output.stdout).expect("text"), said);
    }
}
