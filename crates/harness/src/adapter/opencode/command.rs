//! What the profile's command leaves of what Devbox gives OpenCode. It is read as text: this is no
//! shell. So nothing counts as OpenCode itself but a form that surely is.

use super::{CONTENT, DISABLE_PROJECT, PROJECT_DISABLE};

/// The variables that say where OpenCode's settings are.
const MOVING: [&str; 4] = [
    "OPENCODE_CONFIG",
    "OPENCODE_CONFIG_DIR",
    "XDG_CONFIG_HOME",
    "HOME",
];

#[derive(Default)]
pub(super) struct Start {
    /// OpenCode itself with its usual settings locations.
    pub itself: bool,
    pub content: bool,
    pub project: bool,
}

impl Start {
    pub fn overrides(&self) -> bool {
        self.content || self.project
    }
}

/// Admission rejects commands that cannot be read. Asked independently, offer no
/// permission for those commands or for a script that can move the settings.
pub(super) fn start(command: &str) -> Start {
    let Some(line) = crate::profile::invocation(command, None) else {
        return Start::default();
    };
    let sets = |name: &str| line.assignments.iter().any(|(key, _)| key == name);
    Start {
        itself: line.words[0].rsplit('/').next() == Some("opencode")
            && !line.unresolved
            && !MOVING.into_iter().any(sets),
        content: sets(CONTENT),
        project: sets(DISABLE_PROJECT) || sets(PROJECT_DISABLE),
    }
}

/// The command overrides what the child inherits, including an explicit empty value.
pub(super) fn effective(
    place: &crate::adapter::Place<'_>,
    key: &str,
) -> Option<std::ffi::OsString> {
    let line = crate::profile::invocation(place.command, Some(place.home));
    line.and_then(|line| {
        line.assignments
            .into_iter()
            .rev()
            .find(|(name, _)| name == key)
    })
    .map(|(_, value)| value.into())
    .or_else(|| (place.var)(key))
}

pub(super) fn project_disabled(place: &crate::adapter::Place<'_>) -> bool {
    effective(place, PROJECT_DISABLE)
        .or_else(|| effective(place, DISABLE_PROJECT))
        .is_some_and(|value| !matches!(value.to_str(), Some("0" | "false")))
}
