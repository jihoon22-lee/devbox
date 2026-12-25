//! What the full check says about a `tool.*` row besides its text: where the tool was found,
//! which of the two Devbox runs, and whether it can be used.
use super::agent_tools::older;
use super::extended::version;
use super::{
    AgentCommand, AgentTool, DockerProbe, Probe, Probed, RustVersions, ToolLookup, tmux_at_least,
};
use devbox_protocol::system::{
    Check, SignIn, ToolCheck, ToolPlace, ToolResult, ToolShell, UnknownReason,
};

const TMUX_MINIMUM: (u32, u32) = (3, 2);

/// What a row knows about its tool besides where it is.
#[derive(Default)]
struct Facts {
    /// Devbox prefers the interactive shell's executable: the agent CLIs.
    agent: bool,
    /// `None` when the tool is never asked for one.
    version: Option<Option<String>>,
    /// The version the tool has to reach, when it is below it.
    needs: Option<String>,
    /// There but unusable for another reason.
    broken: bool,
}

/// The first row of the result table that fits.
fn classify(lookup: Probed<ToolLookup>, facts: Facts) -> ToolCheck {
    let Ok(ToolLookup {
        login, interactive, ..
    }) = lookup
    else {
        return ToolCheck {
            result: ToolResult::Unknown,
            reason: Some(UnknownReason::NotChecked),
            login: ToolPlace::NotAsked,
            interactive: ToolPlace::NotAsked,
            runs: None,
            version: None,
            needs: None,
            sign_in: None,
        };
    };
    let on_login = matches!(login, ToolPlace::Found { .. });
    let on_interactive = matches!(interactive, ToolPlace::Found { .. });
    let runs = if facts.agent && on_interactive {
        Some(ToolShell::Interactive)
    } else {
        on_login.then_some(ToolShell::Login)
    };
    let wants_version = facts.version.is_some();
    let version = runs.and(facts.version.flatten());
    let mut needs = None;
    let (result, reason) = if login == ToolPlace::NoAnswer && runs.is_none() {
        (ToolResult::Unknown, Some(UnknownReason::NotChecked))
    } else if !on_login && interactive == ToolPlace::NoAnswer {
        (ToolResult::Unknown, Some(UnknownReason::ShellNoAnswer))
    } else if !on_login && !on_interactive {
        (ToolResult::Missing, None)
    } else if runs.is_none() {
        (ToolResult::Problem, None)
    } else if wants_version && version.is_none() {
        (ToolResult::Unknown, Some(UnknownReason::VersionNoAnswer))
    } else if facts.needs.is_some() {
        needs = facts.needs;
        (ToolResult::Old, None)
    } else if facts.broken {
        (ToolResult::Problem, None)
    } else {
        (ToolResult::Ok, None)
    };
    ToolCheck {
        result,
        reason,
        login,
        interactive,
        runs,
        version,
        needs,
        sign_in: None,
    }
}

pub(super) fn agent(
    tool: AgentTool,
    found: Probed<Option<AgentCommand>>,
    lookup: Probed<ToolLookup>,
) -> ToolCheck {
    let version = found.ok().flatten().and_then(|command| command.version);
    let needs = tool.verified_minimum().filter(|minimum| {
        version
            .as_deref()
            .is_some_and(|version| older(version, minimum))
    });
    classify(
        lookup,
        Facts {
            agent: true,
            needs: needs.map(Into::into),
            version: Some(version),
            broken: false,
        },
    )
}

/// `git`, `gh`, `node` and `pnpm`, which Devbox starts from the daemon's `PATH`.
pub(super) fn on_path(p: &dyn Probe, path: &str, tool: &str) -> ToolCheck {
    let lookup = p.tool_lookup(tool, path);
    // `pnpm` is never run: corepack's can start a download even for `--version`.
    let asked = (tool != "pnpm").then(|| {
        let text = lookup.as_ref().ok().and_then(|l| l.version.as_deref());
        version(text)
    });
    classify(
        lookup,
        Facts {
            version: asked,
            ..Facts::default()
        },
    )
}

pub(super) fn tmux(p: &dyn Probe, path: &str, running: Option<&str>, affected: bool) -> ToolCheck {
    let word = running
        .and_then(|text| text.strip_prefix("tmux "))
        .map(str::trim)
        .filter(|word| {
            word.len() <= 32
                && word.bytes().any(|b| b.is_ascii_digit())
                && word
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
                && word.contains('.')
        });
    let old = word.is_some() && !running.is_some_and(|text| tmux_at_least(text, TMUX_MINIMUM));
    classify(
        p.tool_lookup("tmux", path),
        Facts {
            version: Some(word.map(Into::into)),
            needs: old.then(|| format!("{}.{}", TMUX_MINIMUM.0, TMUX_MINIMUM.1)),
            broken: affected,
            ..Facts::default()
        },
    )
}

/// Rust is `cargo` and `rustc` together: a side has it only with both. The paths are
/// `cargo`'s and the version is `rustc`'s.
pub(super) fn rust(p: &dyn Probe, path: &str, versions: Option<&RustVersions>) -> ToolCheck {
    let lookup = p.tool_lookup("cargo", path).and_then(|cargo| {
        let rustc = p.tool_lookup("rustc", path)?;
        Ok(ToolLookup {
            cached: false,
            login: both(cargo.login, &rustc.login),
            interactive: both(cargo.interactive, &rustc.interactive),
            version: None,
        })
    });
    let rustc = versions.and_then(|versions| version(versions.rustc.as_deref()));
    classify(
        lookup,
        Facts {
            version: Some(rustc),
            ..Facts::default()
        },
    )
}

fn both(cargo: ToolPlace, rustc: &ToolPlace) -> ToolPlace {
    match (cargo, rustc) {
        (cargo @ ToolPlace::Found { .. }, ToolPlace::Found { .. }) => cargo,
        (ToolPlace::NoAnswer, _) | (_, ToolPlace::NoAnswer) => ToolPlace::NoAnswer,
        _ => ToolPlace::Missing,
    }
}

pub(super) fn docker(p: &dyn Probe, path: &str, probe: Option<&DockerProbe>) -> ToolCheck {
    classify(
        p.tool_lookup("docker", path),
        Facts {
            version: Some(probe.and_then(|probe| version(probe.version.as_deref()))),
            broken: probe.is_some_and(|probe| probe.responsive != Ok(true)),
            ..Facts::default()
        },
    )
}

/// Puts what a sign-in row read into its tool's row, so nothing is asked twice.
pub(super) fn sign_in(checks: &mut [Check], id: &str, value: SignIn) {
    if let Some(tool) = checks
        .iter_mut()
        .find(|check| check.id == id)
        .and_then(|check| check.tool.as_mut())
    {
        tool.sign_in = Some(value);
    }
}
