//! Check omp's MCP selector support before it can read the work folder.
use super::{Instant, LaunchError, Path, ToolProfile, adapter, tool_line};
use crate::{
    chat::{command::isolate, probe::rpc_version},
    command_path::ResolvedCommand,
};
const UNSUPPORTED: &str = "MCP 서버를 끌 수 있는 omp 버전인지 확인하지 못해 설정 없이 열 수 없습니다. omp 19.8.0 이상을 설치하고 다시 확인하세요.";

pub(super) async fn selector(
    profile: &ToolProfile,
    seen: Option<ResolvedCommand>,
    mut version: Option<String>,
    data: &Path,
    until: Instant,
) -> std::result::Result<Option<String>, LaunchError> {
    if version.is_none()
        && let Some(parsed) = devbox_harness::profile::invocation(&profile.command, None)
    {
        let mut line = tool_line(profile, seen, &[]);
        if isolate(&mut line, &parsed).is_some() {
            version = rpc_version(
                adapter::Family::Omp,
                &line,
                &data.join("agent-probe"),
                until,
            )
            .await;
        }
    }
    supported(version)
}

fn supported(version: Option<String>) -> std::result::Result<Option<String>, LaunchError> {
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

    #[test]
    fn review_unsupported_or_unknown_versions_cannot_select_mcp() {
        for version in [None, Some("older"), Some("19.4.1")] {
            assert!(supported(version.map(Into::into)).is_err());
        }
        assert!(supported(Some("19.8.0".into())).is_ok());
    }
}
