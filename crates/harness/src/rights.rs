//! What a chosen permission lets a tool do without asking, in three steps, to compare one tool with
//! another: a conversation gives work only to an agent that may do no more than itself.

use crate::adapter::Family;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// What is done without asking the user, least first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Rights {
    /// Reading.
    Reads,
    /// Also changing files in the work folder; for some tools the commands in it too.
    Edits,
    /// Everything.
    All,
}

/// The step of one permission. A conversation that gives work counts as little and one that gets
/// it counts as much: where that is not clear the two differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reach {
    pub parent: Rights,
    pub child: Rights,
}

/// Every permission a conversation can be opened with, first as a parent and then as a child.
const STEPS: [(Family, &str, Rights, Rights); 17] = {
    use Family::*;
    use Rights::*;
    [
        (Codex, "read-only", Reads, Reads),
        // Its sandbox keeps the commands, which are not asked about either, to the folder.
        (Codex, "workspace", Edits, Edits),
        (Codex, "full", All, All),
        (Claude, "plan", Reads, Reads),
        (Claude, "default", Reads, Reads),
        (Claude, "acceptEdits", Edits, Edits),
        (Claude, "bypassPermissions", All, All),
        (OpenCode, "ask", Reads, Reads),
        (Antigravity, "plan", Reads, Reads),
        (Antigravity, "default", Reads, Reads),
        // It may write a hook into the folder, and that one runs unasked.
        (Antigravity, "accept-edits", Edits, All),
        (Pi, "unasked", All, All),
        (Omp, "always-ask", Reads, Reads),
        // Its edits are not kept to the folder, and one of the folder's settings ends the
        // questions about commands.
        (Omp, "write", Edits, All),
        (Omp, "yolo", All, All),
        (Synthetic, "narrow", Reads, Reads),
        (Synthetic, "wide", All, All),
    ]
};

/// `None` for whatever is not in the table: such a permission can neither give nor get work.
pub fn reach(family: Family, permission: &str) -> Option<Reach> {
    STEPS
        .iter()
        .find(|(of, value, ..)| (*of, *value) == (family, permission))
        .map(|&(_, _, parent, child)| Reach { parent, child })
}

/// Additional grants can only raise the estimate for a child. Unknown modes still
/// have no step, even if the parent can do everything. None means uncertain arguments.
pub fn child(family: Family, permission: &str, arguments: Option<&[String]>) -> Option<Rights> {
    let step = reach(family, permission)?.child;
    Some(
        if arguments.is_some_and(|args| known_arguments(family, args)) {
            step
        } else {
            Rights::All
        },
    )
}

fn known_arguments(family: Family, arguments: &[String]) -> bool {
    use Family::*;
    let valued: &[&str] = match family {
        Claude => &[
            "--model",
            "--effort",
            "--fallback-model",
            "--append-system-prompt",
        ],
        Antigravity => &["--model", "--effort"],
        OpenCode => &["--model"],
        Pi | Omp => &["--model", "--thinking"],
        Codex | Synthetic | Registered => &[],
    };
    let mut words = arguments.iter().map(String::as_str);
    while let Some(word) = words.next() {
        if matches!(
            (family, word),
            (Claude, "--verbose") | (Codex, "--no-alt-screen")
        ) {
            continue;
        }
        let (flag, value) = match word.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (word, words.next()),
        };
        // A second option must never disappear into the first one's value.
        if !valued.contains(&flag)
            || value
                .is_none_or(|v| v.is_empty() || v.starts_with('-') || v.contains(['*', '?', '~']))
        {
            return false;
        }
    }
    true
}

/// The lowest version whose calls of Devbox's tools were checked. Empty for a tool the user
/// registered: no version is, and [`crate::adapter::older`] then says that it cannot tell.
pub fn delegates_from(family: Family) -> &'static str {
    match family {
        Family::Codex => "0.180.0",
        Family::Claude => "2.1.357",
        Family::OpenCode => "2.6.3",
        Family::Antigravity => "1.6.4",
        Family::Pi => "1.10.0",
        Family::Omp => "19.8.0",
        Family::Synthetic => "1.0.0",
        Family::Registered => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::{FolderSettings, older, tool};
    use Family::*;
    use Rights::*;
    use std::collections::BTreeSet;

    /// Every tool that offers a permission, with the command of its profile.
    const TOOLS: [(Family, &str); 7] = [
        (Codex, "codex"),
        (Claude, "claude"),
        (OpenCode, "opencode"),
        (Antigravity, "agy"),
        (Pi, "pi"),
        (Omp, "omp"),
        (Synthetic, "synthetic"),
    ];

    #[test]
    fn every_choice_of_every_tool_has_a_step() {
        for (family, command) in TOOLS {
            let mut offered = BTreeSet::new();
            for trust in [
                FolderSettings::Use,
                FolderSettings::Without,
                FolderSettings::NotAsked,
            ] {
                for choice in tool(family).permissions(trust, &[], command) {
                    let step = reach(family, &choice.value);
                    assert!(step.is_some(), "{family:?} {}", choice.value);
                    offered.insert(choice.value);
                }
            }
            let known = STEPS.iter().filter(|(of, ..)| *of == family);
            let known: BTreeSet<_> = known.map(|(_, value, ..)| (*value).to_owned()).collect();
            assert_eq!(known, offered, "{family:?}");
        }
    }

    #[test]
    fn an_unknown_mode_has_no_step() {
        let unknown = [
            "auto",
            "dontAsk",
            "",
            "--dangerously-skip-permissions",
            "wild",
            "Read-Only",
            "read-only ",
        ];
        for (family, _) in TOOLS {
            for value in unknown {
                assert_eq!(reach(family, value), None, "{family:?} {value:?}");
            }
        }
        // The value of another tool says nothing, and nothing is known of a registered one.
        assert_eq!(reach(Codex, "plan"), None);
        assert_eq!(reach(Pi, "yolo"), None);
        for (_, value, ..) in STEPS {
            assert_eq!(reach(Registered, value), None, "{value}");
        }
    }

    #[test]
    fn a_child_is_never_counted_lower_than_a_parent() {
        let mut wider = Vec::new();
        for (family, value, parent, child) in STEPS {
            assert!(child >= parent, "{family:?} {value}");
            if child != parent {
                wider.push((family, value));
            }
        }
        assert_eq!(wider, [(Antigravity, "accept-edits"), (Omp, "write")]);
    }

    #[test]
    fn every_step_is_the_one_that_was_agreed() {
        for (family, value, parent, child) in [
            (Codex, "read-only", Reads, Reads),
            (Codex, "workspace", Edits, Edits),
            (Codex, "full", All, All),
            (Claude, "plan", Reads, Reads),
            (Claude, "default", Reads, Reads),
            (Claude, "acceptEdits", Edits, Edits),
            (Claude, "bypassPermissions", All, All),
            (OpenCode, "ask", Reads, Reads),
            (Antigravity, "plan", Reads, Reads),
            (Antigravity, "default", Reads, Reads),
            (Antigravity, "accept-edits", Edits, All),
            (Pi, "unasked", All, All),
            (Omp, "always-ask", Reads, Reads),
            (Omp, "write", Edits, All),
            (Omp, "yolo", All, All),
            (Synthetic, "narrow", Reads, Reads),
            (Synthetic, "wide", All, All),
        ] {
            let agreed = Some(Reach { parent, child });
            assert_eq!(reach(family, value), agreed, "{family:?} {value}");
        }
        assert!(Reads < Edits && Edits < All);
    }

    #[test]
    fn a_profile_can_only_raise_the_child_step() {
        for (family, mode, option, value) in [
            (Claude, "default", "--model", "chosen"),
            (Antigravity, "plan", "--effort", "high"),
            (OpenCode, "ask", "--model", "chosen"),
            (Omp, "always-ask", "--thinking", "high"),
        ] {
            let known = [option.into(), value.into()];
            assert_eq!(child(family, mode, Some(&known)), Some(Reads));
            let other = ["--unknown".into()];
            assert_eq!(child(family, mode, Some(&other)), Some(All));
            assert_eq!(child(family, mode, None), Some(All));
            assert_eq!(child(family, "unknown", Some(&other)), None);
            assert_eq!(reach(family, mode).expect("mode").parent, Reads);
        }
    }

    #[test]
    fn a_version_nobody_checked_gives_no_work() {
        for (family, needed) in [
            (Codex, "0.180.0"),
            (Claude, "2.1.357"),
            (OpenCode, "2.6.3"),
            (Antigravity, "1.6.4"),
            (Pi, "1.10.0"),
            (Omp, "19.8.0"),
            (Synthetic, "1.0.0"),
        ] {
            assert_eq!(delegates_from(family), needed);
            assert_eq!(older(needed, delegates_from(family)), Some(false));
        }
        assert_eq!(older("99.0.0", delegates_from(Registered)), None);
    }
}
