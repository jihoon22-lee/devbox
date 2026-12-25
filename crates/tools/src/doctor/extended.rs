use super::checks::{Scope, check};
use super::{AgentAuth, AgentTool, Probe, ProbeIssue, Probed, tool_row};
use devbox_protocol::system::{Check, SignIn, Status};

pub(super) fn unknown(id: &str, issue: ProbeIssue, fix: &str) -> Check {
    let message = match issue {
        ProbeIssue::Timeout => "확인하지 못함: 2초 시한을 초과했습니다",
        ProbeIssue::Missing => "확인하지 못함: 필요한 파일이나 명령을 찾지 못했습니다",
        ProbeIssue::Unavailable => "확인하지 못함: 읽기 또는 명령 실행에 실패했습니다",
        ProbeIssue::UnsupportedCapability => {
            "확인하지 못함: 설치된 CLI가 읽기 전용 확인 옵션을 지원하지 않습니다"
        }
        ProbeIssue::InvalidData => "확인하지 못함: 응답 형식이나 크기가 올바르지 않습니다",
    };
    check(id, Status::Warn, message, Some(fix))
}
fn auth(agent: AgentTool, value: Probed<AgentAuth>) -> Check {
    let id = format!("auth.{}", agent.binary());
    let fix =
        "CLI에서 로그인 상태를 확인하세요. 키링·환경 변수 인증은 파일 존재만으로 판단하지 않습니다";
    match value {
        Ok(value) => match (version(value.version.as_deref()), value.file_present) {
            (Some(version), true) => check(
                &id,
                Status::Ok,
                format!(
                    "{} {version} · 인증 파일 존재 확인(인증 유효성은 확인하지 않음)",
                    agent.binary()
                ),
                None,
            ),
            _ => check(
                &id,
                Status::Warn,
                "CLI 버전 또는 인증 파일을 확인하지 못했습니다(인증 유효성은 확인하지 않음)",
                Some(fix),
            ),
        },
        Err(issue) => unknown(&id, issue, fix),
    }
}
/// Render only the numeric version core, never arbitrary CLI output/paths.
pub(super) fn version(text: Option<&str>) -> Option<String> {
    text?.split_whitespace().find_map(|word| {
        let word = word.strip_prefix('v').unwrap_or(word);
        let number: String = word
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        let parts: Vec<_> = number.split('.').collect();
        (number.len() <= 32 && parts.len() >= 2 && parts.iter().all(|part| !part.is_empty()))
            .then_some(number)
    })
}
fn evidence(id: &str, value: Probed<bool>, ok: &str, missing: &str, fix: &str) -> Check {
    match value {
        Ok(true) => check(id, Status::Ok, ok, None),
        Ok(false) => check(id, Status::Warn, missing, Some(fix)),
        Err(issue) => unknown(id, issue, fix),
    }
}
/// Appends the rows. In the full check it also describes the two tools only read here, and
/// copies what the sign-in rows read into their tools' rows.
pub(super) fn checks(
    p: &dyn Probe,
    scope: Scope,
    want: &dyn Fn(&str) -> bool,
    out: &mut Vec<Check>,
) {
    let idle_fix = "앱 연결을 유지하세요. 선택적으로 Windows .wslconfig의 [general] instanceIdleTimeout=-1을 검토하세요(자동 변경 안 함)";
    let idle = want("wsl.idle").then(|| match p
        .wsl_config()
        .and_then(|text| super::wsl::idle_settings(text.as_deref()))
    {
        Ok(value) => check(
            "wsl.idle",
            if value.instance_ms == -1 {
                Status::Ok
            } else {
                Status::Warn
            },
            format!(
                "instanceIdleTimeout={}ms · vmIdleTimeout={}ms (설정 파일 기준, 적용 여부는 확인하지 않음)",
                value.instance_ms, value.vm_ms
            ),
            (value.instance_ms != -1).then_some(idle_fix),
        ),
        // The one thing this probe can lack is its reader: Windows' `powershell.exe`.
        Err(ProbeIssue::Missing) => check(
            "wsl.idle",
            Status::Warn,
            "확인하지 못함: 점검한 PATH에 powershell.exe가 없어 Windows의 .wslconfig를 읽지 못했습니다",
            Some(
                "Windows의 %USERPROFILE%\\.wslconfig에서 [general] instanceIdleTimeout을 직접 확인하세요. 여기서 보려면 WSL의 PATH에 Windows 폴더가 있어야 합니다(/etc/wsl.conf의 [interop] appendWindowsPath를 끄지 않았는지 확인한 뒤 셸 환경 다시 읽기)",
            ),
        ),
        Err(issue) => unknown("wsl.idle", issue, idle_fix),
    });
    let rust = want("tool.rust").then(|| {
        let rust_fix = "rustup 공식 설치 안내를 확인하고 cargo·rustc가 PATH에 있는지 확인하세요";
        let rust_versions = p.rust_versions();
        let mut row = match &rust_versions {
            Ok(value) => match (
                version(value.cargo.as_deref()),
                version(value.rustc.as_deref()),
            ) {
                (Some(cargo), Some(rustc)) => check(
                    "tool.rust",
                    Status::Ok,
                    format!("cargo {cargo} · rustc {rustc}"),
                    None,
                ),
                _ => check(
                    "tool.rust",
                    Status::Warn,
                    "cargo·rustc 버전을 확인하지 못했습니다",
                    Some(rust_fix),
                ),
            },
            Err(issue) => unknown("tool.rust", *issue, rust_fix),
        };
        if scope == Scope::Full {
            let path = p.daemon_path();
            row.tool = Some(tool_row::rust(p, &path, rust_versions.as_ref().ok()));
        }
        row
    });
    let docker = want("tool.docker").then(|| {
        let docker_fix = "Docker Desktop 설치·실행 상태와 이 배포판의 WSL 연동을 확인하세요";
        let docker_probe = p.docker();
        let mut row = match &docker_probe {
            Ok(value) => match (version(value.version.as_deref()), value.responsive) {
                (Some(version), Ok(true)) => check(
                    "tool.docker",
                    Status::Ok,
                    format!("Docker {version} · 데몬 응답 확인"),
                    None,
                ),
                (_, Err(issue)) => unknown("tool.docker", issue, docker_fix),
                _ => check(
                    "tool.docker",
                    Status::Warn,
                    "Docker CLI 또는 데몬 응답을 확인하지 못했습니다",
                    Some(docker_fix),
                ),
            },
            Err(issue) => unknown("tool.docker", *issue, docker_fix),
        };
        if scope == Scope::Full {
            let path = p.daemon_path();
            row.tool = Some(tool_row::docker(p, &path, docker_probe.as_ref().ok()));
        }
        row
    });
    let gh = want("auth.gh").then(|| p.gh_authenticated());
    out.extend([idle, rust, docker].into_iter().flatten());
    if let Some(gh) = gh {
        let gh_fix = if matches!(gh, Err(ProbeIssue::UnsupportedCapability)) {
            "GitHub CLI를 업데이트해 --no-refresh 지원을 확인하세요. 자동 인증 조회는 생략했습니다"
        } else {
            "gh auth login으로 로그인 상태를 확인하세요"
        };
        out.push(evidence(
            "auth.gh",
            gh,
            "GitHub CLI 인증 상태 확인",
            "GitHub CLI 인증 상태를 확인하지 못했습니다",
            gh_fix,
        ));
    }
    let gh_sign_in = match gh {
        Some(Ok(true)) => SignIn::SignedIn,
        Some(Ok(false)) => SignIn::SignedOut,
        Some(Err(_)) | None => SignIn::NotChecked,
    };
    tool_row::sign_in(out, "tool.gh", gh_sign_in);
    for agent in [AgentTool::Claude, AgentTool::Codex] {
        // The version comes from the agent CLI lookup, which the start-up check leaves out.
        if scope == Scope::Full {
            let value = want(&format!("auth.{}", agent.binary())).then(|| p.agent_auth(agent));
            let sign_in = match &value {
                Some(Ok(value)) if value.file_present => SignIn::File,
                Some(Ok(_)) => SignIn::NoFile,
                Some(Err(_)) | None => SignIn::NotChecked,
            };
            tool_row::sign_in(out, &format!("tool.{}", agent.binary()), sign_in);
            if let Some(value) = value {
                out.push(auth(agent, value));
            }
        }
        // Global settings are not read: each task is started with its hooks attached.
        let hook = format!("hook.{}", agent.binary());
        if want(&hook) {
            out.push(check(
                &hook,
                Status::Ok,
                "devbox가 작업마다 연결합니다",
                None,
            ));
        }
    }
}
