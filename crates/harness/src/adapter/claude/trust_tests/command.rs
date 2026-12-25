//! What the profile's command adds to the question of the folder.

use super::*;

const PLUGINS: &str = r#"{"enabledPlugins": {"p@m": true}}"#;

#[test]
fn a_file_the_command_names_cannot_be_left_out() {
    let (_keep, root) = root();
    fs::create_dir_all(root.join("w")).expect("folder");
    let own = format!("claude --settings={}", root.join("w/own.json").display());
    let commands = [
        ("claude", true, vec![]),
        ("claude --mcp-config=/x/a.json", true, vec![]),
        ("claude --plugin-dir ~/p", true, vec![]),
        ("claude --setting-sources project", true, vec![]),
        (
            "claude --mcp-config tools.json",
            false,
            vec!["w/tools.json"],
        ),
        (
            "claude --mcp-config /a.json b.json --model opus",
            false,
            vec!["w/b.json"],
        ),
        ("claude --settings=own.json", false, vec!["w/own.json"]),
        (own.as_str(), false, vec!["w/own.json"]),
        ("claude --agents b.json opus", false, vec!["w/b.json"]),
        ("claude --agents=own.json", false, vec!["w/own.json"]),
        ("claude --agents /x/a.json", true, vec![]),
        // The user's own text.
        ("claude --agents '{\"a\": {}}'", true, vec![]),
        ("claude --agents=\"{}\" --model opus", true, vec![]),
        ("claude --agent own.json", true, vec![]),
    ];
    // What is not there yet cannot be left out either.
    for (command, without, _) in &commands {
        let trust = look(&root, "w", None, command);
        assert_eq!(trust.without, *without, "{command}");
        assert_eq!(trust.files, Vec::<PathBuf>::new(), "{command}");
    }
    for file in ["w/tools.json", "w/b.json", "w/own.json", "w/opus"] {
        write(&root, file, "");
    }
    write(&root, "home/p/x", "");
    for (command, without, listed) in &commands {
        let trust = look(&root, "w", None, command);
        assert_eq!(trust.without, *without, "{command}");
        assert_eq!(relative(&root, &trust), *listed, "{command}");
    }
}

/// The tool reads the skills, commands and agents of a folder it is given, and not when only the
/// user's own settings are used: these can be left out. What was not looked into cannot.
#[test]
fn a_folder_the_command_adds_is_asked_about() {
    let (_keep, root) = root();
    eight(&root, "shared");
    eight(&root, "w/sub");
    eight(&root, "home/more");
    write(&root, "plain/.claude/settings.json", "");
    write(&root, "home/.claude/skills/own/SKILL.md", "");
    write(&root, "home/.claude/settings.json", PLUGINS);
    write(&root, "file", "");
    link(&root, "w/link", "shared");
    link(&root, "w/gone", "nowhere");
    let three = [SKILL, COMMAND, AGENT];
    let shared = below(&[("shared", &three)]);
    let whole = format!("claude --add-dir={}", root.join("shared").display());
    let rows: [(&str, bool, Vec<String>); 15] = [
        ("claude", true, vec![]),
        ("claude --model opus", true, vec![]),
        ("claude --add-dir ../shared", true, shared.clone()),
        ("claude --add-dir=../shared", true, shared.clone()),
        (&whole, true, shared.clone()),
        // The same folder by whatever name, once.
        ("claude --add-dir ../shared link ../w/link/.", true, shared),
        (
            "claude --add-dir sub ../shared --model ~/more",
            true,
            below(&[("shared", &three), ("w/sub", &three)]),
        ),
        (
            "claude --add-dir sub --add-dir ~/more",
            true,
            below(&[("home/more", &three), ("w/sub", &three)]),
        ),
        // Nothing there, none of the three in it, no folder.
        ("claude --add-dir missing", true, vec![]),
        ("claude --add-dir ../plain", true, vec![]),
        ("claude --add-dir ../file", true, vec![]),
        // The user's own, which the tool reads anyway.
        ("claude --add-dir ../home", true, vec![]),
        // Not to be looked into from here.
        (
            "claude --add-dir gone",
            false,
            vec!["w/gone/.claude".into()],
        ),
        (
            "claude --add-dir /proc/self/cwd/x",
            false,
            vec!["/proc/self/cwd/x/.claude".into()],
        ),
        // Not worked out, as for the other options.
        (
            "claude --add-dir \"./$X\"",
            false,
            vec!["--add-dir ./$X".into()],
        ),
    ];
    for (command, without, listed) in rows {
        let trust = look(&root, "w", None, command);
        assert_eq!(trust.without, without, "{command}");
        let named = trust.files.iter().map(|file| {
            let file = file.strip_prefix(&root).unwrap_or(file);
            file.to_str().expect("UTF-8").to_owned()
        });
        assert_eq!(
            named.chain(trust.unresolved).collect::<Vec<_>>(),
            listed,
            "{command}"
        );
    }
    // What it says of the other options stays.
    let trust = look(&root, "w", None, "claude --add-dir sub --settings=own.json");
    assert!(!trust.without);
    assert_eq!(relative(&root, &trust), below(&[("w/sub", &three)]));
}

#[test]
fn an_added_folder_that_cannot_be_read_counts_as_found() {
    let (_keep, root) = root();
    fs::create_dir_all(root.join("w")).expect("folder");
    for (closed, without) in [
        ("away", false),
        ("away/.claude", false),
        // Its settings were read.
        ("away/.claude/skills", true),
    ] {
        eight(&root, "away");
        let folder = root.join(closed);
        let mode = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode));
        mode(0o000).expect("closed");
        // Root reads it anyway.
        let refused = fs::read_dir(&folder).is_err();
        let trust = look(&root, "w", None, "claude --add-dir ../away");
        mode(0o700).expect("opened");
        if refused {
            assert_eq!(trust.without, without, "{closed}");
            assert_eq!(relative(&root, &trust), ["away/.claude"], "{closed}");
        }
    }
}

/// The tool takes plugins from the settings of an added folder. Nobody has seen that it leaves
/// them out with only the user's own settings.
#[test]
fn plugins_of_an_added_folder_cannot_be_left_out() {
    let texts = [
        (PLUGINS, true),
        (r#"{"model": "x", "extraKnownMarketplaces": {}}"#, true),
        (r#"{"enabled\u0050lugins": {}}"#, true),
        // Not to be read as the settings they are.
        (r#"{"enabledPlugins": {}} // mine"#, true),
        ("{", true),
        (r#"{"model": "x", "hooks": {"enabledPlugins": 1}}"#, false),
        ("{}", false),
        ("", false),
        (" \n", false),
    ];
    for name in ["settings.json", "settings.local.json"] {
        let (_keep, root) = root();
        fs::create_dir_all(root.join("w")).expect("folder");
        let file = format!("more/.claude/{name}");
        for (text, asked) in texts {
            write(&root, &file, text);
            let trust = look(&root, "w", None, "claude --add-dir ../more");
            assert_eq!(trust.without, !asked, "{name} {text}");
            let listed = if asked { vec![file.clone()] } else { vec![] };
            assert_eq!(relative(&root, &trust), listed, "{name} {text}");
        }
        let unread = |what: &str| {
            let trust = look(&root, "w", None, "claude --add-dir ../more");
            assert!(!trust.without, "{name} {what}");
            assert_eq!(relative(&root, &trust), [&*file], "{name} {what}");
        };
        let path = root.join(&file);
        let mode = |mode| fs::set_permissions(&path, fs::Permissions::from_mode(mode));
        mode(0o000).expect("closed");
        // Root reads it anyway.
        if fs::read(&path).is_err() {
            unread("closed");
        }
        fs::remove_file(&path).expect("removed");
        link(&root, &file, "nowhere");
        unread("a link to nothing");
        fs::remove_file(&path).expect("removed");
        fs::create_dir(&path).expect("folder");
        unread("a folder");
    }
}

#[test]
fn literal_added_folders_are_searched_by_their_real_name() {
    let (_keep, root) = root();
    fs::create_dir_all(root.join("w")).expect("folder");
    fs::create_dir_all(root.join("home")).expect("home");
    let file = "공유 폴더/.claude/settings.json";
    write(&root, file, PLUGINS);
    for command in [
        "claude  --add-dir   '../공유 폴더'",
        "claude --agents '{}' --add-dir '../공유 폴더'",
        r#"nice -n 5 claude --add-dir "$HOME/../공유 폴더""#,
        r#"claude --add-dir="../공유 폴더""#,
        r#"claude --add-dir ../공유\ 폴더"#,
        r#"env A=1 claude --add"-dir" ../공유\ 폴더"#,
    ] {
        let trust = look(&root, "w", None, command);
        assert_eq!(relative(&root, &trust), [file], "{command}");
        assert!(!trust.without);
    }
}

#[test]
fn a_personal_script_with_quoted_options_needs_consent_each_time() {
    let (_keep, root) = root();
    fs::create_dir_all(root.join("w")).expect("folder");
    write(&root, "공유 폴더/.claude/settings.json", PLUGINS);
    for (arguments, option) in [
        (r#"--add"-dir" '../공유 폴더'"#, "--add-dir"),
        (r#"--set'tings'=own.json"#, "--settings"),
        (r#"--plugin"-dir" ../more"#, "--plugin-dir"),
        (r#"--mcp\-config mcp.json"#, "--mcp-config"),
        (r#"--age'nts' own.json"#, "--agents"),
    ] {
        let command = format!("~/bin/my-claude {arguments}");
        let trust = look(&root, "w", None, &command);
        assert!(trust.ask_each_time && !trust.without, "{command}");
        assert!(trust.unresolved.iter().any(|word| word.starts_with(option)));
    }
    for command in [
        "X=--settings claude --model opus",
        "my-claude --model '--settings-file'",
        "my-claude --append-system-prompt 'ignore --settings here'",
    ] {
        let trust = look(&root, "w", None, command);
        assert!(trust.without && !trust.ask_each_time, "{command}");
    }
}
