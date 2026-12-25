//! Check omp's MCP selector support before it can read the work folder.
use super::{LaunchError, adapter, variable};
use crate::command_path::ResolvedCommand;

const UNSUPPORTED: &str = "MCP 서버를 끌 수 있는 omp 버전인지 확인하지 못해 설정 없이 열 수 없습니다. omp 19.8.0 이상을 설치하고 다시 확인하세요.";

pub(super) async fn selector(
    seen: Option<ResolvedCommand>,
    mut version: Option<String>,
) -> std::result::Result<Option<String>, LaunchError> {
    if version.is_none()
        && let Some(path) = seen.filter(|p| p.program.file_name().is_some_and(|name| name == "omp"))
    {
        version =
            crate::command_path::version(&path.program, &variable("PATH").unwrap_or_default())
                .await;
    }
    if version
        .as_deref()
        .and_then(|v| adapter::older(v, adapter::omp::OMP_MIN_VERSION))
        != Some(false)
    {
        return Err(LaunchError::Refused {
            text: UNSUPPORTED.into(),
        });
    }
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn review_unsupported_or_unknown_versions_cannot_select_mcp() {
        for version in [None, Some("older"), Some("19.4.1")] {
            assert!(selector(None, version.map(Into::into)).await.is_err());
        }
        assert!(selector(None, Some("19.8.0".into())).await.is_ok());
    }
}
