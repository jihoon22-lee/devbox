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

/// Only the injected agent window may close itself.
pub fn allows_agent_close(caller_label: &str) -> bool {
    caller_label
        .strip_prefix("popout-agent-")
        .is_some_and(|id| !id.is_empty())
}

/// Restricts `open_external` and `open_file_location` to main and agent detail popouts.
pub fn allows_external(caller_label: &str) -> bool {
    caller_label == "main" || caller_label.starts_with("popout-agent-")
}

/// Restricts `open_external_editor` to main and code editor popouts.
pub fn allows_external_editor(caller_label: &str) -> bool {
    caller_label == "main" || caller_label.starts_with("popout-code-")
}

/// Restricts `popout_set_title` to popout windows so popouts cannot retitle `main` or `capture`.
pub fn allows_popout_title(caller_label: &str) -> bool {
    caller_label.starts_with("popout-")
}

/// Sanitize and bound a popout window title: strip control/bidi formatting chars, collapse
/// whitespace, cap at 120 Unicode scalar values, and ensure a `" — Devbox"` suffix.
pub fn sanitize_popout_title(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}') {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let bounded: String = cleaned.chars().take(120).collect();
    let trimmed = bounded.trim();
    if trimmed.is_empty() || trimmed == "Devbox" {
        "Devbox".into()
    } else if trimmed.ends_with(" — Devbox") {
        trimmed.into()
    } else {
        format!("{trimmed} — Devbox")
    }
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

        assert!(allows_popout_title("popout-agent-1234"));
        assert!(allows_popout_title("popout-terminal-1234"));
        assert!(!allows_popout_title("main"));
        assert!(!allows_popout_title("capture"));
    }
    #[test]
    fn only_an_agent_popout_can_close_itself() {
        assert!(allows_agent_close("popout-agent-1234"));
        for label in [
            "main",
            "capture",
            "popout-agents-grid-main",
            "popout-code-1234",
            "popout-terminal-1234",
            "popout-note-1234",
            "popout-agent-",
        ] {
            assert!(!allows_agent_close(label));
        }
        let source = include_str!("../platform/popout.rs")
            .split_whitespace()
            .collect::<String>();
        assert!(source.contains("fnagent_popout_close(window:WebviewWindow)"));
        assert!(source.contains("allows_agent_close(window.label())"));
        assert!(source.contains("window.close()"));
    }

    #[test]
    fn reused_popouts_never_enter_destructive_initialization() {
        let popout = include_str!("../platform/popout.rs");
        let window = include_str!("../platform/window.rs");
        assert!(
            !window.contains(".destroy()"),
            "never discard a live window from a WebView callback"
        );
        let (reuse, build) = popout.split_once("WebviewWindowBuilder::new").unwrap();
        assert!(reuse.contains("window.is_visible()?"));
        assert!(!reuse.contains(".destroy()"));
        assert!(build.contains(".visible(false)"));
        assert!(build.contains("window.is_visible(), Ok(false)"));
        assert_eq!(build.matches(".destroy()").count(), 1);
    }

    #[test]
    fn webview_callbacks_release_wry_lock_before_window_events() {
        let window = include_str!("../platform/window.rs")
            .split_whitespace()
            .collect::<String>();
        // Wry holds window_id while the callback runs. Presence listeners evaluate
        // script through that same lock, even when called on the UI thread.
        let callbacks = window.split(".with_webview(").skip(1).collect::<Vec<_>>();
        assert_eq!(
            callbacks.len(),
            1,
            "share the COM-only callback across windows"
        );
        let callback = callbacks[0].split_once("})").unwrap().0;
        assert!(callback.contains("disable_browser_accelerators(webview)"));
        for reentrant in [
            "run_on_main_thread(",
            "show_window(",
            "focus_window(",
            "report(",
            "emit_to(",
        ] {
            assert!(
                !callback.contains(reentrant),
                "{reentrant} while Wry holds window_id"
            );
        }
        let capture = include_str!("../platform/capture.rs");
        assert!(
            capture.contains(".run_on_main_thread(") || window.contains(".run_on_main_thread(")
        );
    }

    #[test]
    fn popout_display_errors_do_not_log_path_bearing_window_labels() {
        for source in [
            include_str!("../platform/window.rs"),
            include_str!("../platform/popout.rs"),
        ] {
            for log in source.split("eprintln!(").skip(1) {
                let args = log.split(");").next().unwrap().split("),").next().unwrap();
                assert!(
                    !args.contains("label"),
                    "a short note path is reversible from its label"
                );
            }
        }
    }

    #[test]
    fn sanitize_popout_title_strips_controls_caps_length_and_appends_brand() {
        assert_eq!(sanitize_popout_title(""), "Devbox");
        assert_eq!(sanitize_popout_title("   \n\t  "), "Devbox");
        assert_eq!(sanitize_popout_title("Devbox"), "Devbox");
        assert_eq!(
            sanitize_popout_title("Fix\r\nlogin\u{202e}\tbug"),
            "Fix login bug — Devbox"
        );
        assert_eq!(
            sanitize_popout_title("notes.md — Devbox"),
            "notes.md — Devbox"
        );
        let long = "가".repeat(200);
        let title = sanitize_popout_title(&long);
        assert!(title.ends_with(" — Devbox"));
        assert_eq!(
            title.strip_suffix(" — Devbox").unwrap().chars().count(),
            120
        );
    }

    #[test]
    fn every_window_leaves_drag_and_drop_to_the_page() {
        // Tauri's file-drop handler takes WebView2's drop target on Windows, and HTML drags die with it.
        fn building(folder: &std::path::Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    building(&path, found);
                } else if path.extension().is_some_and(|extension| extension == "rs") {
                    let source = std::fs::read_to_string(&path).unwrap();
                    if source.contains("WindowBuilder::") || source.contains("WebviewBuilder::") {
                        found.push(path.file_name().unwrap().to_string_lossy().into_owned());
                    }
                }
            }
        }
        let mut found = Vec::new();
        building(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/platform"),
            &mut found,
        );
        found.sort();
        assert_eq!(found, ["capture.rs", "popout.rs"]);

        for source in [
            include_str!("../platform/popout.rs"),
            include_str!("../platform/capture.rs"),
        ] {
            let builders = source
                .split("WebviewWindowBuilder::new")
                .skip(1)
                .collect::<Vec<_>>();
            assert!(!builders.is_empty());
            for builder in builders {
                let (settings, _) = builder.split_once(".build()").unwrap();
                assert!(settings.contains(".disable_drag_drop_handler()"));
            }
        }

        let config: serde_json::Value =
            serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        let main = config["app"]["windows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|window| window["label"] == "main")
            .unwrap();
        assert_eq!(main["dragDropEnabled"], false);
    }
}
