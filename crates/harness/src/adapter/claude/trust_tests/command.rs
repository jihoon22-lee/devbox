//! What the profile's command adds to the question of the folder.

use super::*;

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
/// user's own settings are used: these can be left out.
#[test]
fn a_folder_the_command_adds_is_asked_about() {
    let (_keep, root) = root();
    eight(&root, "shared");
    eight(&root, "w/sub");
    eight(&root, "home/more");
    write(&root, "plain/.claude/settings.json", "");
    write(&root, "home/.claude/skills/own/SKILL.md", "");
    write(&root, "file", "");
    link(&root, "w/link", "shared");
    link(&root, "w/gone", "nowhere");
    let three = [SKILL, COMMAND, AGENT];
    let shared = below(&[("shared", &three)]);
    let whole = format!("claude --add-dir={}", root.join("shared").display());
    let rows: [(&str, Vec<String>); 15] = [
        ("claude", vec![]),
        ("claude --model opus", vec![]),
        ("claude --add-dir ../shared", shared.clone()),
        ("claude --add-dir=../shared", shared.clone()),
        (&whole, shared.clone()),
        // The same folder by whatever name, once.
        ("claude --add-dir ../shared link ../w/link/.", shared),
        (
            "claude --add-dir sub ../shared --model ~/more",
            below(&[("shared", &three), ("w/sub", &three)]),
        ),
        (
            "claude --add-dir sub --add-dir ~/more",
            below(&[("home/more", &three), ("w/sub", &three)]),
        ),
        // Nothing there, none of the three in it, no folder.
        ("claude --add-dir missing", vec![]),
        ("claude --add-dir ../plain", vec![]),
        ("claude --add-dir ../file", vec![]),
        // The user's own, which the tool reads anyway.
        ("claude --add-dir ../home", vec![]),
        // Not to be looked into from here.
        ("claude --add-dir gone", vec!["w/gone/.claude".into()]),
        (
            "claude --add-dir /proc/self/cwd/x",
            vec!["/proc/self/cwd/x/.claude".into()],
        ),
        // Not worked out, as for the other options.
        ("claude --add-dir \"$X\"", vec!["w/--add-dir \"$X\"".into()]),
    ];
    for (command, listed) in rows {
        let trust = look(&root, "w", None, command);
        assert!(trust.without, "{command}");
        let named = trust.files.iter().map(|file| {
            let file = file.strip_prefix(&root).unwrap_or(file);
            file.to_str().expect("UTF-8").to_owned()
        });
        assert_eq!(named.collect::<Vec<_>>(), listed, "{command}");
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
    for closed in ["away", "away/.claude", "away/.claude/skills"] {
        eight(&root, "away");
        let folder = root.join(closed);
        let mode = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode));
        mode(0o000).expect("closed");
        // Root reads it anyway.
        let refused = fs::read_dir(&folder).is_err();
        let trust = look(&root, "w", None, "claude --add-dir ../away");
        mode(0o700).expect("opened");
        if refused {
            assert!(trust.without, "{closed}");
            assert_eq!(relative(&root, &trust), ["away/.claude"], "{closed}");
        }
    }
}
