use crate::profile::{Hooks, ToolProfile, chat_family, configured, configured_lenient};
use devbox_harness::adapter::Family;
use devbox_protocol::system::StartupProblem;
use std::path::Path;

fn config(entries: &str) -> devbox_core::config::AgentsConfig {
    toml::from_str::<devbox_core::Config>(entries)
        .expect("owned config")
        .agents
}

fn entry(rest: &str) -> String {
    format!("[[agents.profiles]]\nid='goose'\nlabel='Goose'\ncommand='goose'\n{rest}\n")
}

/// The one profile of this entry, or what is told of the entry that is skipped.
fn read(rest: &str) -> Result<ToolProfile, String> {
    let config = config(&entry(rest));
    let strict = configured(&config);
    let (mut profiles, problems) = configured_lenient(&config, false);
    match profiles.pop() {
        Some(profile) => {
            assert!(problems.is_empty(), "{problems:?}");
            assert_eq!(strict.expect("strict"), std::slice::from_ref(&profile));
            Ok(profile)
        }
        None => {
            assert!(strict.is_err(), "{rest}");
            let [StartupProblem::ConfigSection { message, .. }] = problems.as_slice() else {
                panic!("one problem: {problems:?}");
            };
            Err(message.clone())
        }
    }
}

#[test]
fn a_registered_tool_can_hold_a_conversation() {
    let goose = read("hooks='none'\nacp=['goose','acp']").expect("a profile");
    assert_eq!(
        goose.acp.as_deref(),
        Some(&["goose".into(), "acp".into()][..])
    );
    assert_eq!(chat_family(&goose), Some(Family::Registered));
    // The terminal runs what it ran before.
    assert_eq!(
        (goose.command.as_str(), goose.hooks),
        ("goose", Hooks::None)
    );

    let terminal = read("hooks='none'").expect("a profile");
    assert_eq!(
        (terminal.acp.as_ref(), chat_family(&terminal)),
        (None, None)
    );
}

#[test]
fn the_program_is_a_name_an_absolute_path_or_one_of_the_home() {
    for program in ["goose", "goose-1.2", "/opt/goose/bin/goose", "~/bin/goose"] {
        assert!(
            read(&format!("hooks='none'\nacp=['{program}']")).is_ok(),
            "{program}"
        );
    }
    for program in [
        ".",
        "..",
        "./goose",
        "bin/goose",
        "../goose",
        "~other/goose",
        "~/",
    ] {
        let told = read(&format!("hooks='none'\nacp=['{program}']")).expect_err(program);
        assert_eq!(
            told,
            "entry 1 (id \"goose\"): invalid acp for profile goose: \
             the program must be a name, an absolute path or a path that starts with ~/"
        );
    }
}

#[test]
fn what_cannot_be_started_is_told() {
    let start = "must start with the program to run";
    let control = "must not have control characters";
    let many = "takes up to 32 texts of up to 4 KiB each";
    let texts = |count: usize| format!("acp=[{}]", vec!["'x'"; count].join(","));
    let long = |bytes: usize| format!("acp=['x','{}']", "a".repeat(bytes));
    for (acp, reason) in [
        ("acp=[]", start),
        ("acp=['']", start),
        ("acp=['  ']", start),
        ("acp=[\"go\\nose\"]", control),
        ("acp=['goose', \"a\\u0000b\"]", control),
        (texts(33).as_str(), many),
        (long(4097).as_str(), many),
    ] {
        let told = read(&format!("hooks='none'\n{acp}")).expect_err(acp);
        let wanted = format!("entry 1 (id \"goose\"): invalid acp for profile goose: {reason}");
        assert_eq!(told, wanted);
    }
    for acp in [texts(32), long(4096), "acp=['goose','','$HOME','*']".into()] {
        assert!(read(&format!("hooks='none'\n{acp}")).is_ok(), "{acp:.40}");
    }
    // Neither a literal command nor a list of texts.
    for acp in ["acp='goose && other'", "acp=[1]"] {
        assert!(read(&format!("hooks='none'\n{acp}")).is_err(), "{acp}");
    }
}

#[test]
fn only_a_tool_nothing_is_connected_to_takes_it() {
    for hooks in ["claude", "codex", "opencode", "pi", "antigravity", "omp"] {
        let told = read(&format!("hooks='{hooks}'\nacp=['goose']")).expect_err(hooks);
        assert_eq!(
            told,
            "entry 1 (id \"goose\"): invalid acp for profile goose: \
             only a profile with hooks = \"none\" takes it"
        );
    }
}

#[test]
fn a_broken_entry_leaves_the_others() {
    let two = config(&format!(
        "{}[[agents.profiles]]\nid='mine'\nlabel='Mine'\ncommand='mine'\nhooks='none'\n",
        entry("hooks='none'\nacp=[]")
    ));
    let (profiles, problems) = configured_lenient(&two, false);
    let ids: Vec<_> = profiles.iter().map(|profile| profile.id.as_str()).collect();
    assert_eq!((ids, problems.len()), (vec!["mine"], 1));
}

#[test]
fn a_profile_of_an_earlier_version_is_read_and_written_as_it_was() {
    let before = concat!(
        r#"{"id":"goose","label":"Goose","command":"goose","hooks":"none","#,
        r#""waitingPatterns":["ready"],"promptArg":null}"#
    );
    let profile: ToolProfile = serde_json::from_str(before).expect("a profile");
    assert_eq!(profile.acp, None);
    assert_eq!(serde_json::to_string(&profile).expect("JSON"), before);
}

#[test]
fn only_the_home_is_put_in_and_nothing_else_is_replaced() {
    let home = Path::new("/home/u");
    let program = |text: &str| super::program(text, home);
    assert_eq!(program("~/bin/goose"), "/home/u/bin/goose");
    for same in ["goose", "/opt/goose", "$HOME", "~", "goose*"] {
        assert_eq!(program(same), same);
    }
}

#[test]
fn registered_forms_preserve_exact_arguments_and_require_an_independent_program() {
    for acp in [
        r#"["npx", "my-tool", "two words", ""]"#,
        r#"["npx", ["my-tool", "two words", ""]]"#,
        r#""npx my-tool 'two words' ''""#,
    ] {
        let profile = read(&format!("hooks='none'\nacp={acp}")).expect("registered");
        assert_eq!(
            profile.acp.expect("command"),
            ["npx", "my-tool", "two words", ""]
        );
    }
    for acp in [
        r#"["./npx", ["tool"]]"#,
        r#""bin/npx tool""#,
        r#""npx tool && other""#,
    ] {
        assert!(read(&format!("hooks='none'\nacp={acp}")).is_err(), "{acp}");
    }
}

#[test]
fn review_home_paths_cannot_discard_the_home_folder() {
    for acp in [
        "['~//bin/tool']",
        "'~//bin/tool acp'",
        "['~///bin/tool',['acp']]",
    ] {
        let told = read(&format!("hooks='none'\nacp={acp}")).expect_err(acp);
        assert!(told.contains(
            "the program must be a name, an absolute path or a path that starts with ~/"
        ));
    }
}
