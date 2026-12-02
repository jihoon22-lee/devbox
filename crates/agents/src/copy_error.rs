//! Sanitized, actionable error mapping for `[agent] copy` preparation failures.
use crate::model::AgentsError;
use devbox_projects::config::ConfigError;
use devbox_protocol::Fail;
use std::path::Path;

pub(crate) fn copy_failure(repo: &Path, worktree: &Path, error: ConfigError) -> Fail<AgentsError> {
    let rel = |p: &Path| {
        p.strip_prefix(worktree)
            .or_else(|_| p.strip_prefix(repo))
            .ok()
            .filter(|r| !r.as_os_str().is_empty())
            .map(|r| r.to_string_lossy().into_owned())
    };
    let (path, reason) = match &error {
        ConfigError::DestinationExists { path } => (rel(path), "exists"),
        ConfigError::UnsafePath { path } => (rel(path), "unsafe_path"),
        ConfigError::Io { path, source } => {
            tracing::warn!(reason = "io", kind = ?source.kind(), "[agent] copy failed");
            (rel(path), "io")
        }
        _ => (None, "invalid"),
    };
    if !matches!(&error, ConfigError::Io { .. }) {
        tracing::warn!(reason, "[agent] copy failed");
    }
    AgentsError::CopyFailed {
        path,
        reason: reason.into(),
    }
    .into()
}

pub(crate) fn copy_failed_reason(path: Option<&str>, reason: &str) -> String {
    let raw = match path.filter(|p| !p.is_empty()) {
        Some(p) => format!("copy_failed:{reason}:{p}"),
        None => format!("copy_failed:{reason}"),
    };
    crate::limits::attention_message(&raw)
}

pub(crate) fn copy_failed_notice(path: Option<&str>, reason: &str) -> String {
    let target = path
        .filter(|p| !p.is_empty())
        .map(|p| format!("({p})"))
        .unwrap_or_default();
    let detail = match reason {
        "exists" => format!("복사 대상{target}이 작업 폴더에 이미 있습니다."),
        "unsafe_path" => {
            format!("복사 경로{target}가 프로젝트 밖이거나 심볼릭 링크를 포함합니다.")
        }
        _ => format!("설정된 파일{target}을 작업 폴더로 복사하지 못했습니다."),
    };
    crate::limits::attention_message(&format!(
        "[agent] copy 실패: {detail} .devbox/devbox.toml의 [agent] copy 경로와 파일 권한을 확인한 뒤 다시 시작하세요."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn copy_failure_sanitizes_paths_and_strips_raw_io_messages() {
        let repo = Path::new("/owned/project");
        let wt = Path::new("/owned/project-agents/fix");
        let exists = copy_failure(
            repo,
            wt,
            ConfigError::DestinationExists {
                path: wt.join(".env.local"),
            },
        );
        assert!(matches!(
            exists,
            Fail::Domain(AgentsError::CopyFailed { path: Some(ref p), ref reason })
                if p == ".env.local" && reason == "exists"
        ));
        let unsafe_outside = copy_failure(
            repo,
            wt,
            ConfigError::UnsafePath {
                path: PathBuf::from("/etc/passwd"),
            },
        );
        assert!(matches!(
            unsafe_outside,
            Fail::Domain(AgentsError::CopyFailed { path: None, ref reason })
                if reason == "unsafe_path"
        ));
        let io_err = copy_failure(
            repo,
            wt,
            ConfigError::Io {
                path: repo.join("config/secret.json"),
                source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "RAW_OS_ERR"),
            },
        );
        let Fail::Domain(domain) = io_err else {
            panic!("expected domain CopyFailed");
        };
        let wire = serde_json::to_string(&domain).expect("serialize");
        assert!(wire.contains("config/secret.json"));
        assert!(!wire.contains("/owned/project"));
        assert!(!wire.contains("RAW_OS_ERR"));
    }
}
