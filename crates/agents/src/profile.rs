// crates/agents/src/profile.rs
use crate::{family_patterns::family_patterns, watch::WaitingPatterns};
use devbox_harness::adapter::Family;
use devbox_protocol::system::{SectionEffect, StartupProblem};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Hooks {
    Claude,
    Codex,
    Opencode,
    Pi,
    /// The Antigravity CLI (`agy`): hooks from a folder devbox adds to the run (see `antigravity`).
    Antigravity,
    /// Oh My Pi. In a terminal nothing is connected to it, as with `None`.
    Omp,
    None,
    /// The scripted tool of the tests, only for `test-*` instances and `accept`.
    Synthetic,
}

/// The adapter family of a profile that can be started as a conversation.
pub(crate) fn chat_family(profile: &ToolProfile) -> Option<Family> {
    match profile.hooks {
        Hooks::Claude => Some(Family::Claude),
        Hooks::Codex => Some(Family::Codex),
        Hooks::Synthetic => Some(Family::Synthetic),
        Hooks::Opencode => Some(Family::OpenCode),
        Hooks::Antigravity => Some(Family::Antigravity),
        Hooks::Pi => Some(Family::Pi),
        Hooks::Omp => Some(Family::Omp),
        // Any tool that speaks the protocol, once the user says how it is started.
        Hooks::None => profile.acp.as_ref().map(|_| Family::Registered),
    }
}

impl Hooks {
    /// In a terminal the command runs as it is written: devbox adds nothing and hears nothing.
    pub(crate) fn plain(self) -> bool {
        matches!(self, Self::None | Self::Omp)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolProfile {
    pub id: String,
    pub label: String,
    pub command: String,
    pub hooks: Hooks,
    // `waiting_patterns` is accepted too, the way the rest of `config.toml` is spelled.
    #[serde(default, alias = "waiting_patterns")]
    pub waiting_patterns: Vec<String>,
    /// How a profile with `hooks = "none"` or `"omp"` gets the task's prompt as an argument (see
    /// `prompt_arg`).
    /// Without it the prompt is not passed.
    #[serde(default, alias = "prompt_arg")]
    pub prompt_arg: Option<String>,
    /// How a conversation starts a tool that speaks the Agent Client Protocol: its program and
    /// arguments (see `acp_command`). Without it the tool runs only in a terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "crate::acp_command::deserialize")]
    #[ts(optional)]
    pub acp: Option<Vec<String>>,
}

impl ToolProfile {
    /// A literal ACP settings prefix still launches the registered tool. A command
    /// changing its own PATH or HOME keeps the normal shell-command rules.
    pub(crate) fn lookup_program(&self) -> Option<String> {
        if let Some(family @ (Family::OpenCode | Family::Antigravity)) = chat_family(self)
            && let Some(line) = devbox_harness::profile::invocation(&self.command, None)
            && !line
                .assignments
                .iter()
                .any(|(key, _)| matches!(key.as_str(), "PATH" | "HOME"))
            && let Some(program) = line.words.into_iter().next()
            && (!program.contains('/') || program.starts_with('/'))
            && program.rsplit('/').next() == Some(crate::reserve::program_name(family).as_str())
        {
            return Some(program);
        }
        crate::command_path::program_of(&self.command).map(str::to_owned)
    }
}

/// 기본 프로필. 입력 대기 화면 패턴은 프로필이 아니라 `hooks`를 따라 붙는다(`family_patterns`).
pub fn builtin() -> Vec<ToolProfile> {
    let profile = |id: &str, label: &str, command: &str, hooks| ToolProfile {
        id: id.into(),
        label: label.into(),
        command: command.into(),
        hooks,
        waiting_patterns: Vec::new(),
        prompt_arg: None,
        acp: None,
    };
    vec![
        profile("codex", "Codex", "codex", Hooks::Codex),
        profile("claude", "Claude Code", "claude", Hooks::Claude),
        profile("antigravity", "Antigravity", "agy", Hooks::Antigravity),
        profile("opencode", "opencode", "opencode", Hooks::Opencode),
        profile("pi", "pi", "pi", Hooks::Pi),
        profile("omp", "omp", "omp", Hooks::Omp),
    ]
}

pub fn resolve(custom: &[ToolProfile], id: &str) -> Option<ToolProfile> {
    custom
        .iter()
        .chain(builtin().iter())
        .find(|p| p.id == id)
        .cloned()
}

/// Parse domain-owned profile types without making core depend on agents.
pub fn configured(
    config: &devbox_core::config::AgentsConfig,
) -> Result<Vec<ToolProfile>, ProfileError> {
    let profiles: Vec<ToolProfile> = config
        .profiles
        .iter()
        .cloned()
        .map(toml::Value::try_into)
        .collect::<Result<_, toml::de::Error>>()?;
    compiled(&crate::model::AgentProfiles {
        items: profiles.clone(),
        ..Default::default()
    })?;
    Ok(profiles)
}

/// Like [`configured`], but an invalid entry, or a later entry repeating an id, is skipped
/// and reported instead of failing the whole list. Builtin profiles stay available.
pub fn configured_lenient(
    config: &devbox_core::config::AgentsConfig,
    test_tools: bool,
) -> (Vec<ToolProfile>, Vec<StartupProblem>) {
    let file = config
        .profiles_file
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    let (mut profiles, mut problems) = (Vec::new(), Vec::new());
    let mut ids = std::collections::HashSet::new();
    for (index, value) in config.profiles.iter().enumerate() {
        let id = value.get("id").and_then(toml::Value::as_str);
        // The first entry with an id owns it, even when that entry is invalid.
        let checked = match id {
            Some(id) if !ids.insert(id) => Err("duplicate id".to_owned()),
            _ => entry(value).and_then(|profile| {
                if profile.hooks == Hooks::Synthetic && !test_tools {
                    Err("hooks \"synthetic\" is for test instances only".to_owned())
                } else {
                    Ok(profile)
                }
            }),
        };
        match checked {
            Ok(profile) => profiles.push(profile),
            Err(message) => {
                let label = match id {
                    Some(id) => format!("entry {} (id {id:?})", index + 1),
                    None => format!("entry {}", index + 1),
                };
                // Regex errors draw a caret diagram over several lines.
                let message = message.split_whitespace().collect::<Vec<_>>().join(" ");
                problems.push(StartupProblem::ConfigSection {
                    file: file.clone(),
                    section: "agents.profiles".into(),
                    message: format!("{label}: {message}"),
                    // The other entries and the builtin profiles still work.
                    effect: SectionEffect::Ignored,
                });
            }
        }
    }
    (profiles, problems)
}

/// One `[[agents.profiles]]` entry as [`configured`] would accept it.
fn entry(value: &toml::Value) -> Result<ToolProfile, String> {
    // Serde also reads a positional array as a struct; entries must be tables.
    if !value.is_table() {
        return Err("must be a table".into());
    }
    let profile: ToolProfile = value
        .clone()
        .try_into()
        .map_err(|error: toml::de::Error| error.message().to_owned())?;
    compiled(&crate::model::AgentProfiles {
        items: vec![profile.clone()],
        ..Default::default()
    })
    .map_err(|error| error.to_string())?;
    Ok(profile)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_known_tool_can_hold_a_conversation() {
        let family = |hooks| {
            let mut profile = builtin().remove(0);
            profile.hooks = hooks;
            chat_family(&profile)
        };
        assert_eq!(family(Hooks::Codex), Some(Family::Codex));
        assert_eq!(family(Hooks::Claude), Some(Family::Claude));
        assert_eq!(family(Hooks::Synthetic), Some(Family::Synthetic));
        assert_eq!(family(Hooks::Opencode), Some(Family::OpenCode));
        assert_eq!(family(Hooks::Antigravity), Some(Family::Antigravity));
        assert_eq!(family(Hooks::Pi), Some(Family::Pi));
        assert_eq!(family(Hooks::Omp), Some(Family::Omp));
        assert_eq!(family(Hooks::None), None);
    }

    #[test]
    fn duplicate_configured_ids_are_rejected_instead_of_mixing_launch_and_waiting_rules() {
        for id in ["codex", "custom"] {
            let text = format!(
                "[[agents.profiles]]\nid='{id}'\nlabel='First'\ncommand='first'\nhooks='codex'\nwaitingPatterns=['first']\n[[agents.profiles]]\nid='{id}'\nlabel='Second'\ncommand='second'\nhooks='none'\nwaitingPatterns=['second']\n"
            );
            let config: devbox_core::Config = toml::from_str(&text).expect("owned config");
            assert!(
                configured(&config.agents).is_err(),
                "duplicate {id} must be rejected"
            );
        }
    }
    #[test]
    fn duplicate_programmatic_ids_are_rejected_by_the_waiting_profile_compiler() {
        let first = ToolProfile {
            id: "custom".into(),
            label: "First".into(),
            command: "first".into(),
            hooks: Hooks::Codex,
            waiting_patterns: vec!["first".into()],
            prompt_arg: None,
            acp: None,
        };
        let mut second = first.clone();
        second.command = "second".into();
        second.waiting_patterns = vec!["second".into()];
        assert!(
            compiled(&crate::model::AgentProfiles {
                items: vec![first, second],
                ..Default::default()
            })
            .is_err()
        );
    }
    fn config(text: &str) -> devbox_core::config::AgentsConfig {
        let mut config = toml::from_str::<devbox_core::Config>(text)
            .expect("owned config")
            .agents;
        config.profiles_file = Some("/owned/config.toml".into());
        config
    }
    /// `(section, message)` of each problem, which must all name the profiles' file. A skipped
    /// entry leaves the other profiles working, so each one is only ignored.
    fn reported(problems: &[StartupProblem]) -> Vec<(String, String)> {
        problems
            .iter()
            .map(|problem| match problem {
                StartupProblem::ConfigSection {
                    file,
                    section,
                    message,
                    effect,
                } => {
                    assert_eq!(file, "/owned/config.toml");
                    assert_eq!(*effect, SectionEffect::Ignored, "{message}");
                    (section.clone(), message.clone())
                }
                other => panic!("unexpected problem {other:?}"),
            })
            .collect()
    }
    #[test]
    fn snake_case_waiting_patterns_alias_is_accepted() {
        let config = config(
            "[[agents.profiles]]\nid='x'\nlabel='X'\ncommand='x'\nhooks='none'\nwaiting_patterns=['ready']\n",
        );
        let (profiles, problems) = configured_lenient(&config, false);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(profiles[0].waiting_patterns, ["ready"]);
        assert_eq!(
            configured(&config).expect("strict")[0].waiting_patterns,
            ["ready"]
        );
    }
    #[test]
    fn invalid_profile_is_skipped_and_reported_while_builtins_remain() {
        let mut config = config(concat!(
            "[[agents.profiles]]\nid='mine'\nlabel='Mine'\ncommand='mine'\nhooks='none'\n",
            "[[agents.profiles]]\nid='claude'\nlabel='Broken'\ncommand='claude'\nhooks='invalid'\n",
            "[[agents.profiles]]\nid='regex'\nlabel='R'\ncommand='r'\nhooks='none'\nwaitingPatterns=['(']\n",
        ));
        // Serde would read a positional array as a profile; only tables are entries.
        config.profiles.push(toml::Value::Array(vec![
            "x".into(),
            "X".into(),
            "x".into(),
            "none".into(),
        ]));
        let (profiles, problems) = configured_lenient(&config, false);
        assert_eq!(
            profiles.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["mine"]
        );
        let problems = reported(&problems);
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(
            problems
                .iter()
                .all(|(section, _)| section == "agents.profiles")
        );
        assert!(
            problems[0].1.starts_with("entry 2 (id \"claude\"): "),
            "{problems:?}"
        );
        assert!(
            problems[1].1.starts_with("entry 3 (id \"regex\"): "),
            "{problems:?}"
        );
        assert!(problems[2].1.starts_with("entry 4: "), "{problems:?}");
        assert_eq!(
            resolve(&profiles, "claude").expect("builtin").label,
            "Claude Code"
        );
        assert!(resolve(&profiles, "codex").is_some());
        assert!(
            compiled(&crate::model::AgentProfiles {
                items: profiles,
                ..Default::default()
            })
            .is_ok()
        );
    }
    #[test]
    fn duplicate_custom_id_keeps_the_first_and_reports_the_second() {
        let both = config(concat!(
            "[[agents.profiles]]\nid='custom'\nlabel='First'\ncommand='first'\nhooks='none'\n",
            "[[agents.profiles]]\nid='custom'\nlabel='Second'\ncommand='second'\nhooks='none'\n",
        ));
        let (profiles, problems) = configured_lenient(&both, false);
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].label, "First");
        let problems = reported(&problems);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].1, "entry 2 (id \"custom\"): duplicate id");
        // The first entry owns the id even when it is invalid.
        let first_invalid = config(concat!(
            "[[agents.profiles]]\nid='custom'\nlabel='First'\ncommand='first'\nhooks='bad'\n",
            "[[agents.profiles]]\nid='custom'\nlabel='Second'\ncommand='second'\nhooks='none'\n",
        ));
        let (profiles, problems) = configured_lenient(&first_invalid, false);
        assert!(profiles.is_empty());
        let problems = reported(&problems);
        assert_eq!(problems[1].1, "entry 2 (id \"custom\"): duplicate id");
    }
    #[test]
    fn builtin_profiles_follow_the_conversation_tool_order() {
        let builtin = builtin();
        let order: Vec<_> = builtin
            .iter()
            .map(|p| (p.id.as_str(), p.label.as_str(), p.command.as_str(), p.hooks))
            .collect();
        assert_eq!(
            order,
            [
                ("codex", "Codex", "codex", Hooks::Codex),
                ("claude", "Claude Code", "claude", Hooks::Claude),
                ("antigravity", "Antigravity", "agy", Hooks::Antigravity),
                ("opencode", "opencode", "opencode", Hooks::Opencode),
                ("pi", "pi", "pi", Hooks::Pi),
                ("omp", "omp", "omp", Hooks::Omp),
            ]
        );
        // Their waiting patterns come with their family, the same for any profile of it.
        assert!(builtin.iter().all(|p| p.waiting_patterns.is_empty()));
        // opencode's plugin reports its prompts, so its pane is matched only for a draft in shell
        // mode (watch_tests: an_opencode_draft_in_shell_mode_is_waiting). pi's trust question is
        // matched on screen too (pi_trust_screen_is_waiting), and so is Claude's, which comes
        // before any of its hooks (claude_folder_trust_dialog_is_waiting), and a Claude draft in
        // shell mode (a_claude_draft_in_shell_mode_is_waiting).
        let family = crate::family_patterns::family_patterns;
        assert!(!family(Hooks::Claude).tail.is_empty());
        assert!(!family(Hooks::Codex).tail.is_empty());
        assert!(!family(Hooks::Codex).screen.is_empty());
        assert!(!family(Hooks::Pi).tail.is_empty());
        assert!(!family(Hooks::Opencode).tail.is_empty());
        assert!(!family(Hooks::Antigravity).tail.is_empty());
        for hooks in [Hooks::None, Hooks::Omp] {
            let none = family(hooks);
            assert!(none.tail.is_empty() && none.screen.is_empty(), "{hooks:?}");
        }
    }
    #[test]
    fn old_hook_values_still_parse() {
        for (value, hooks) in [
            ("claude", Hooks::Claude),
            ("codex", Hooks::Codex),
            ("none", Hooks::None),
            ("opencode", Hooks::Opencode),
            ("pi", Hooks::Pi),
            ("antigravity", Hooks::Antigravity),
            ("omp", Hooks::Omp),
        ] {
            let config = config(&format!(
                "[[agents.profiles]]\nid='x'\nlabel='X'\ncommand='x'\nhooks='{value}'\n"
            ));
            let (profiles, problems) = configured_lenient(&config, false);
            assert!(problems.is_empty(), "{value}: {problems:?}");
            assert_eq!(profiles[0].hooks, hooks, "{value}");
            assert_eq!(configured(&config).expect("strict")[0].hooks, hooks);
            assert_eq!(
                serde_json::to_string(&hooks).expect("wire name"),
                format!("\"{value}\"")
            );
        }
    }
    #[test]
    fn omp_is_known_and_a_profile_of_the_user_with_its_id_wins() {
        let omp = resolve(&[], "omp").expect("builtin");
        assert_eq!(
            (omp.label.as_str(), omp.command.as_str(), &omp.prompt_arg),
            ("omp", "omp", &None)
        );
        for hooks in ["none", "omp"] {
            let config = config(&format!(
                "[[agents.profiles]]\nid='omp'\nlabel='Mine'\ncommand='omp-wrapper'\nhooks='{hooks}'\npromptArg='--'\n"
            ));
            let (profiles, problems) = configured_lenient(&config, false);
            assert!(problems.is_empty(), "{hooks}: {problems:?}");
            let mine = resolve(&profiles, "omp").expect("the user's own");
            assert_eq!(
                (mine.label.as_str(), mine.command.as_str()),
                ("Mine", "omp-wrapper")
            );
            // A terminal task of omp says nothing of its state, as one of any other command.
            assert_eq!(
                crate::prompt_arg::for_launch(&mine, "fix it").as_deref(),
                Some("--")
            );
            assert!(family_patterns(mine.hooks).tail.is_empty());
        }
    }
    #[test]
    fn custom_profiles_override_defaults_and_parse_strictly() {
        let config: devbox_core::Config = toml::from_str("[[agents.profiles]]\nid='claude'\nlabel='Custom'\ncommand='claude --verbose'\nhooks='none'\nwaitingPatterns=['ready']").expect("config");
        let custom = configured(&config.agents).expect("typed profiles");
        assert_eq!(resolve(&custom, "claude").expect("custom").label, "Custom");
        assert_eq!(
            resolve(&custom, "codex").expect("builtin").hooks,
            Hooks::Codex
        );
        assert!(resolve(&custom, "missing").is_none());
        for field in ["unexpected=true", "hooks='invalid'", "waitingPatterns=[1]"] {
            let text = format!("[[agents.profiles]]\nid='x'\nlabel='X'\ncommand='x'\n{field}");
            let config: devbox_core::Config = toml::from_str(&text).expect("neutral config");
            assert!(configured(&config.agents).is_err());
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("invalid agent profiles: {0}")]
    Configuration(#[from] toml::de::Error),
    #[error("duplicate agent profile id: {id}")]
    DuplicateId { id: String },
    #[error("invalid waiting pattern for profile {profile}: {source}")]
    WaitingPattern {
        profile: String,
        #[source]
        source: regex::Error,
    },
    #[error("invalid promptArg for profile {profile}: {reason}")]
    PromptArg {
        profile: String,
        reason: &'static str,
    },
    #[error("invalid acp for profile {profile}: {reason}")]
    Acp {
        profile: String,
        reason: &'static str,
    },
}
/// The waiting patterns of each profile, by id: those of its tool family, then its own
/// `waiting_patterns`. A profile's own patterns add to its family's and never replace them.
pub(crate) fn compiled(
    profiles: &crate::model::AgentProfiles,
) -> Result<std::collections::HashMap<String, WaitingPatterns>, ProfileError> {
    let mut ids = std::collections::HashSet::new();
    for profile in &profiles.items {
        if !ids.insert(&profile.id) {
            return Err(ProfileError::DuplicateId {
                id: profile.id.clone(),
            });
        }
    }
    profiles
        .items
        .iter()
        .map(|p| {
            crate::prompt_arg::check(p)?;
            crate::acp_command::check(p)?;
            let regex = |text: &str| {
                regex::Regex::new(text).map_err(|source| ProfileError::WaitingPattern {
                    profile: p.id.clone(),
                    source,
                })
            };
            let family = family_patterns(p.hooks);
            let mut tail = Vec::with_capacity(family.tail.len() + p.waiting_patterns.len());
            for entry in family.tail {
                tail.push(crate::watch::WaitingRule {
                    regex: regex(entry.pattern)?,
                    reason: Some(entry.reason),
                });
            }
            for text in &p.waiting_patterns {
                tail.push(crate::watch::WaitingRule {
                    regex: regex(text)?,
                    reason: None,
                });
            }
            let screen = family
                .screen
                .iter()
                .map(|entry| {
                    Ok(crate::watch::WaitingRule {
                        regex: regex(&entry.pattern)?,
                        reason: Some(entry.reason),
                    })
                })
                .collect::<Result<_, ProfileError>>()?;
            let patterns = WaitingPatterns {
                tail,
                screen,
                composer: crate::watch::composer(p.hooks),
            };
            Ok((p.id.clone(), patterns))
        })
        .collect()
}
