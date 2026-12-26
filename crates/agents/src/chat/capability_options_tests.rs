use super::*;

#[test]
fn what_follows_the_tools_own_word_is_looked_at() {
    const PROMPTS: &str = "--permission-prompt-tool";
    use Family::{Antigravity, Claude, Codex, OpenCode, Registered};
    let cases: [(Family, &str, Option<&[&str]>); 28] = [
        (Claude, "claude hi", Some(&["hi"])),
        (Claude, "/opt/claude 'fix it' --verbose", Some(&["fix it"])),
        (Claude, "~/.local/bin/claude 'fix it'", Some(&["fix it"])),
        (Claude, "'/opt/my tools/claude' hi", Some(&["hi"])),
        (Claude, "/opt/claude@2/bin/claude hi", Some(&["hi"])),
        (Claude, "env A=1 claude hi", Some(&["hi"])),
        (Claude, "claude", Some(&[])),
        (Claude, "npx claude", Some(&[])),
        (Claude, "npx -y claude hi", Some(&["hi"])),
        (Claude, "nice claude hi", Some(&["hi"])),
        (Claude, "nice -n 5 claude --verbose", Some(&[])),
        (
            Claude,
            "npx claude --permission-prompt-tool x",
            Some(&[PROMPTS]),
        ),
        // No word is the tool's: those before the first option may name it.
        (Claude, "npx @anthropic-ai/claude-code", Some(&[])),
        (
            Claude,
            "npx @anthropic-ai/claude-code --permission-prompt-tool x",
            Some(&[PROMPTS]),
        ),
        (Claude, "claude --settings \"$HOME/x.json\"", Some(&[])),
        (Codex, "codex --sandbox x", Some(&["--sandbox"])),
        (Codex, "npx codex --sandbox x", Some(&["--sandbox"])),
        // The word may be the value of an option of the tool's.
        (
            Codex,
            "npx @openai/codex@latest --sandbox read-only --cd ~/src/codex",
            Some(&["--sandbox", "--cd"]),
        ),
        (
            Codex,
            "npx -y codex --sandbox x",
            Some(&["-y", "--sandbox"]),
        ),
        (Codex, "codex && true", None),
        (Antigravity, "agy --mode plan", Some(&["--mode"])),
        (Antigravity, "agy --sandbox --log-file x", Some(&[])),
        (Antigravity, "nice agy --mode plan", Some(&["--mode"])),
        (Antigravity, "nice -n 5 agy", Some(&[])),
        (
            Antigravity,
            "env A=1 ~/bin/agy --mode plan",
            Some(&["--mode"]),
        ),
        // The tool's name in the store is no word of its command.
        (
            Antigravity,
            "~/antigravity/run --mode plan",
            Some(&["--mode"]),
        ),
        (OpenCode, "opencode --model x", Some(&[])),
        (Registered, "goose --mode \"$X\"", Some(&[])),
    ];
    for (family, command, expected) in cases {
        let found = ignored(family, command);
        let names = found.as_ref().map(|found| {
            let names = found.iter().map(|option| option.name.as_str());
            names.collect::<Vec<_>>()
        });
        assert_eq!(names.as_deref(), expected, "{command}");
    }

    let rights = |command: &str| {
        let found = ignored(Claude, command).expect("words");
        found.iter().map(|option| option.rights).collect::<Vec<_>>()
    };
    let hidden = "npx @anthropic-ai/claude-code --dangerously-skip-permissions \
                      --add-dir ~/src/claude --permission-prompt-tool x";
    assert_eq!(rights(hidden), [false]);
    assert_eq!(rights("nice claude --permission-prompt-tool x"), [true]);
    for (command, said) in [
        ("agy --mode plan", true),
        ("agy --mode=plan --sandbox", false),
    ] {
        let found = ignored(Antigravity, command).expect("words");
        assert_eq!(found.len(), 1, "{command}");
        assert_eq!(found[0].rights, said, "{command}");
    }
}

#[tokio::test]
async fn only_the_tools_own_program_is_told() {
    let cases = [
        (Family::Codex, "codex --enable x", true),
        (Family::Codex, "/usr/bin/codex", true),
        (Family::Codex, "env codex", false),
        (Family::Codex, "env FOO=1 codex", false),
        (Family::Codex, "/usr/bin/env codex", false),
        (Family::Codex, "npx codex", false),
        (Family::Claude, "claude --model opus", true),
        (Family::Claude, "npx claude", false),
        (Family::Synthetic, "python3 tool.py", true),
        (Family::Synthetic, "env python3 tool.py", false),
        (Family::Antigravity, "agy --mode plan", true),
        (Family::Antigravity, "npx agy", false),
        (Family::OpenCode, "/usr/bin/opencode", true),
        (Family::OpenCode, "env opencode", false),
        (Family::Pi, "pi --offline", true),
        (Family::Pi, "npx pi", false),
        (Family::Omp, "/usr/bin/omp", true),
        (Family::Omp, "env omp", false),
        (Family::Omp, "npx omp", false),
        (Family::Registered, "goose", false),
    ];
    for (family, command, told) in cases {
        let profile: ToolProfile = serde_json::from_value(serde_json::json!({
            "id":"p","label":"p","command":command,"hooks":"codex"
        }))
        .expect("profile");
        let found = ResolvedCommand {
            program: "/bin/sh".into(),
            source: crate::command_path::CommandSource::ServicePath,
            version: None,
        };
        let key = key_of(&profile, family, Some(found)).await;
        assert_eq!(key.program.is_some(), told, "{command}");
    }
}
