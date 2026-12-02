use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Terminal,
    Agent,
    AgentsGrid,
    Note,
    Code,
    Capture,
}
impl Kind {
    fn name(&self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Agent => "agent",
            Self::AgentsGrid => "agents-grid",
            Self::Note => "note",
            Self::Code => "code",
            Self::Capture => "capture",
        }
    }
    pub fn target(&self, id: Option<&str>) -> Option<(String, String)> {
        if matches!(self, Self::Capture) {
            return None;
        }
        if id.is_some_and(|id| {
            id.is_empty() || matches!(id, "." | "..") || id.len() > 8192 || id.contains('\0')
        }) {
            return None;
        }
        if matches!(self, Self::AgentsGrid) && id.is_some() {
            return None;
        }
        let suffix = match id {
            Some(id) if id.len() <= 32 => id
                .as_bytes()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            Some(id) => {
                // Hash long IDs so Tauri/Win32 window labels stay bounded while preserving
                // deterministic deduplication and `popout-{kind}-` prefix matching.
                let digest = Sha256::digest(id.as_bytes());
                let mut hex = String::with_capacity(66);
                hex.push_str("h-");
                for b in digest {
                    use std::fmt::Write as _;
                    let _ = write!(&mut hex, "{b:02x}");
                }
                hex
            }
            None => "main".into(),
        };
        let path = id.map(|id| {
            id.as_bytes()
                .iter()
                .map(|b| {
                    if b.is_ascii_alphanumeric() || b"-_.~".contains(b) {
                        (*b as char).to_string()
                    } else {
                        format!("%{b:02X}")
                    }
                })
                .collect::<String>()
        });
        Some((
            format!("popout-{}-{suffix}", self.name()),
            format!(
                "/popout/{}{}",
                self.name(),
                path.map(|p| format!("/{p}")).unwrap_or_default()
            ),
        ))
    }
}

/// Restricts `popout_create` to main plus the two popouts that legitimately open child views.
pub fn allows_popout_create(caller_label: &str, kind: &Kind) -> bool {
    if matches!(kind, Kind::Capture) {
        return false;
    }
    if caller_label == "main" {
        return true;
    }
    if caller_label == "popout-agents-grid-main" {
        return matches!(kind, Kind::Agent);
    }
    if caller_label.starts_with("popout-agent-") {
        return matches!(kind, Kind::Terminal);
    }
    false
}

/// Restricts `open_external` and `open_file_location` to main and agent detail popouts.
pub fn allows_external(caller_label: &str) -> bool {
    caller_label == "main" || caller_label.starts_with("popout-agent-")
}

/// Restricts `open_external_editor` to main and code editor popouts.
pub fn allows_external_editor(caller_label: &str) -> bool {
    caller_label == "main" || caller_label.starts_with("popout-code-")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_and_label_encode_untrusted_ids_without_navigation() {
        let (label, path) = Kind::Code.target(Some("a/b?x#한")).unwrap();
        assert_eq!(label, "popout-code-612f623f7823ed959c");
        assert_eq!(path, "/popout/code/a%2Fb%3Fx%23%ED%95%9C");
        assert!(Kind::Capture.target(None).is_none());
        assert!(Kind::Capture.target(Some("other")).is_none());
        assert!(Kind::Note.target(Some("\0")).is_none());
    }
    #[test]
    fn long_ids_produce_bounded_deterministic_labels_with_kind_prefix() {
        let long_id = "a".repeat(8192);
        let (label1, path1) = Kind::Code.target(Some(&long_id)).unwrap();
        let (label2, _) = Kind::Code.target(Some(&long_id)).unwrap();
        assert_eq!(label1, label2);
        assert!(label1.starts_with("popout-code-h-"));
        assert!(label1.len() <= 80, "label len {}", label1.len());
        assert!(path1.starts_with("/popout/code/"));
        let (uuid_label, _) = Kind::Terminal
            .target(Some("12345678-1234-4123-8123-123456789abc"))
            .unwrap();
        assert_eq!(
            uuid_label,
            "popout-terminal-h-af16785cab34225b1e15dbbe8ec4e03d3dd1236416d577db8b53bc10e22bbbc5"
        );
    }
    #[test]
    fn popout_and_external_caller_authorization_is_least_privilege() {
        assert!(allows_popout_create("main", &Kind::Terminal));
        assert!(allows_popout_create("main", &Kind::Code));
        assert!(!allows_popout_create("main", &Kind::Capture));
        assert!(allows_popout_create(
            "popout-agents-grid-main",
            &Kind::Agent
        ));
        assert!(!allows_popout_create(
            "popout-agents-grid-main",
            &Kind::Terminal
        ));
        assert!(allows_popout_create("popout-agent-1234", &Kind::Terminal));
        assert!(!allows_popout_create("popout-agent-1234", &Kind::Code));
        assert!(!allows_popout_create("capture", &Kind::Terminal));
        assert!(!allows_popout_create("popout-note-1234", &Kind::Terminal));

        assert!(allows_external("main"));
        assert!(allows_external("popout-agent-1234"));
        assert!(!allows_external("capture"));
        assert!(!allows_external("popout-note-1234"));

        assert!(allows_external_editor("main"));
        assert!(allows_external_editor("popout-code-1234"));
        assert!(!allows_external_editor("capture"));
        assert!(!allows_external_editor("popout-agent-1234"));
    }
}
