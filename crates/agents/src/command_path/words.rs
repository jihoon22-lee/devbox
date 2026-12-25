//! The words used for the start window and the profile check.

use devbox_harness::profile::invocation;

pub(crate) fn plain_words(command: &str) -> Option<Vec<String>> {
    let line = invocation(command, None)?;
    (!line.unresolved).then_some(line.words)
}

/// A short option that takes a value consumes the rest of the word. In particular,
/// `codex -cweb_search=live` is a config value, not a worktree option.
fn changes_folder(program: &str, word: &str) -> bool {
    let option = word.split('=').next().unwrap_or_default();
    if option.starts_with("--") {
        return matches!(
            option,
            "--cd"
                | "--cwd"
                | "--chdir"
                | "--dir"
                | "--directory"
                | "--workdir"
                | "--working-dir"
                | "--working-directory"
                | "--worktree"
                | "--project-dir"
                | "--project"
                | "--prefix"
        );
    }
    let Some(short) = option.strip_prefix('-') else {
        return false;
    };
    for flag in short.chars() {
        match (program, flag) {
            ("codex", 'c' | 'm' | 's' | 'a' | 'i' | 'p') => return false,
            ("claude", 'w') | (_, 'C' | 'D') => return true,
            _ => {}
        }
    }
    false
}

pub(crate) fn tool_arguments(command: &str, program: &str) -> impl Iterator<Item = Vec<String>> {
    plain_words(command).into_iter().filter(move |words| words[0].rsplit('/').next() == Some(program)).map(|words| words[1..].to_vec())
}

/// A script can have its own name. A second program or lookup assignment in its
/// arguments makes the launch ambiguous. A trailing '*' denotes an interpreter family.
fn nested(word: &str) -> bool {
    const NAMES: &[&str] = &[
        "claude",
        "codex",
        "opencode",
        "agy",
        "pi",
        "omp",
        "synthetic",
        "env",
        "exec",
        "command",
        "nice",
        "sh",
        "bash",
        "dash",
        "ash",
        "zsh",
        "fish",
        "ksh",
        "csh",
        "tcsh",
        "pwsh",
        "powershell.exe",
        "python*",
        "node*",
        "perl*",
        "ruby*",
        "php*",
        "lua*",
        "npx",
        "npm",
        "pnpm",
        "pnpx",
        "yarn",
        "bunx",
        "bun",
        "deno",
        "uvx",
        "uv",
        "pipx",
        "timeout",
        "nohup",
        "setsid",
        "stdbuf",
        "sudo",
        "doas",
        "su",
        "runuser",
        "time",
        "ionice",
        "chrt",
        "taskset",
        "numactl",
        "prlimit",
        "xargs",
        "watch",
        "script",
        "strace",
        "ltrace",
        "unshare",
        "nsenter",
        "bwrap",
        "firejail",
        "systemd-run",
        "flock",
        "parallel",
        "busybox",
        "direnv",
        "mise",
        "asdf",
        "volta",
        "tmux",
        "screen",
        "ssh",
        "wsl.exe",
        "cmd.exe",
        "docker",
        "podman",
    ];
    if matches!(
        word.split_once('='),
        Some(("PATH" | "PATH+" | "HOME" | "HOME+", _))
    ) {
        return true;
    }
    let name = word.rsplit('/').next().unwrap_or_default();
    NAMES.iter().any(|entry| match entry.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => name == *entry,
    })
}

/// An ACP tool can take a folder as a positional argument. Only a known
/// value-taking option consumes the next word. Never consume another option.
fn acp_changes_folder(program: &str, args: &[String]) -> bool {
    let mut value = false;
    for word in args {
        if !word.starts_with('-') {
            if !value {
                return true;
            }
            value = false;
            continue;
        }
        let option = word.split('=').next().unwrap_or_default();
        if matches!(
            option,
            "--" | "--add-dir" | "--workspace" | "--workspace-dir" | "--folder"
        ) {
            return true;
        }
        value = matches!(
            (program, word.as_str()),
            ("opencode", "--log-level" | "--model" | "-m" | "--port")
                | (
                    "agy",
                    "--model" | "--mode" | "--effort" | "--agent" | "--ide-mcp-port" | "--log-file"
                )
        );
    }
    false
}

/// Admission and reopening check the same words, after the recognized prefixes.
pub(crate) fn end_reaches(command: &str, program: &str) -> bool {
    let Some(line) = invocation(command, None) else {
        return false;
    };
    let name = line.words[0].rsplit('/').next().unwrap_or_default();
    let args = &line.words[1..];
    if args.iter().any(|word| changes_folder(program, word))
        || matches!(program, "opencode" | "agy") && acp_changes_folder(program, args)
    {
        return false;
    }
    if name == program {
        return true;
    }
    if program == "synthetic" && name == "python3" {
        return args
            .first()
            .is_some_and(|script| !script.starts_with('-') && script.ends_with(".py"));
    }
    !super::SHELL_WORDS.contains(&name) && !line.words.iter().any(|word| nested(word))
}

/// An argument naming the work folder would mean something else in the empty start folder.
pub(crate) fn leans_on_folder(command: &str) -> bool {
    invocation(command, None).is_none_or(|line| {
        line.words[1..].iter().any(|word| {
            let value = word
                .strip_prefix('-')
                .and_then(|option| option.split_once('='))
                .map_or(word.as_str(), |(_, value)| value);
            matches!(value, "." | "..") || value.starts_with("./") || value.starts_with("../")
        })
    })
}
