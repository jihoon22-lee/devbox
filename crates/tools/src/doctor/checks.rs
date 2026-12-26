use super::{AgentTool, Probe, Probed};
use devbox_protocol::system::{Check, Status};

pub use devbox_core::tmux_at_least;
pub(super) fn check(
    id: &str,
    status: Status,
    message: impl Into<String>,
    fix: Option<&str>,
) -> Check {
    Check {
        id: id.into(),
        status,
        message: message.into(),
        fix: fix.map(Into::into),
        tool: None,
    }
}
/// Ubuntu packages known to be affected by tmux LP #2169164 (`control_write()` SIGSEGV):
/// 22.04 `< 3.2a-4ubuntu0.3`, 24.04 `< 3.4-1ubuntu0.2`, 26.04 `< 3.6a-2ubuntu0.2`.
/// Also validates the version string (no control chars, numeric epoch, known suffixes)
/// and checks that the running `tmux -V` upstream version matches the package's upstream version.
pub(crate) fn is_ubuntu_lp_2169164_affected(tmux_v_output: &str, pkg_version: &str) -> bool {
    let v = pkg_version.trim();
    if v.is_empty() || v.chars().any(char::is_control) {
        return false;
    }
    let v = match v.split_once(':') {
        Some((epoch, rest)) => {
            if epoch.is_empty() || !epoch.bytes().all(|b| b.is_ascii_digit()) {
                return false;
            }
            rest
        }
        None => v,
    };
    let running = tmux_v_output
        .trim()
        .strip_prefix("tmux ")
        .unwrap_or(tmux_v_output.trim());
    for (upstream, prefix, fixed_minor) in [
        ("3.2a", "3.2a-4", 3_u32),
        ("3.4", "3.4-1", 2_u32),
        ("3.6a", "3.6a-2", 2_u32),
    ] {
        if running != upstream {
            continue;
        }
        let Some(suffix) = v.strip_prefix(prefix) else {
            continue;
        };
        if suffix.is_empty() {
            return true;
        }
        if let Some(build) = suffix.strip_prefix("build") {
            return !build.is_empty() && build.bytes().all(|b| b.is_ascii_digit());
        }
        if let Some(ubuntu) = suffix.strip_prefix("ubuntu0") {
            if ubuntu.is_empty() || ubuntu.starts_with('~') {
                return true;
            }
            if let Some(rest) = ubuntu.strip_prefix('.') {
                let digits_len = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
                if digits_len == 0 {
                    return false;
                }
                let Ok(patch) = rest[..digits_len].parse::<u32>() else {
                    return false;
                };
                let tail = &rest[digits_len..];
                let valid_tail = tail.is_empty()
                    || tail.starts_with('~')
                    || tail.starts_with('+')
                    || tail.starts_with('.')
                    || tail
                        .strip_prefix("build")
                        .is_some_and(|b| !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit()));
                return valid_tail && patch < fixed_minor;
            }
        }
    }
    false
}

fn boolean(
    id: &str,
    value: Probed<bool>,
    missing: Status,
    ok: &str,
    bad: &str,
    fix: &str,
) -> Check {
    match value {
        Ok(true) => check(id, Status::Ok, ok, None),
        Ok(false) => check(id, missing, bad, Some(fix)),
        Err(issue) => super::extended::unknown(id, issue, fix),
    }
}
/// Which rows a doctor run makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Every row: the environment check (`system.doctor`), support bundles and `devbox doctor`.
    Full,
    /// The diagnostic CLI's `--startup` report, without interactive agent CLI lookups.
    Startup,
    /// Only checks that can stop the app after setup, in the same order and environment.
    Launch,
}
pub fn checks(p: &dyn Probe) -> Vec<Check> {
    checks_for(p, Scope::Full)
}
pub fn checks_for(p: &dyn Probe, scope: Scope) -> Vec<Check> {
    rows(p, scope, &|_| true)
}
/// The rows of [`checks`] named in `only`, in the same order, asking only what they need. An ID
/// no row has is left out.
pub fn checks_only(p: &dyn Probe, only: &[String]) -> Vec<Check> {
    let want = |id: &str| only.iter().any(|wanted| wanted == id);
    p.look_only(&programs(&want));
    rows(p, Scope::Full, &want)
}
/// The programs whose places the wanted rows are read from. A sign-in row of an agent needs its
/// CLI's version.
fn programs(want: &dyn Fn(&str) -> bool) -> Vec<&'static str> {
    let mut programs = Vec::new();
    for program in ["git", "gh", "node", "pnpm", "tmux", "docker"] {
        if want(&format!("tool.{program}")) {
            programs.push(program);
        }
    }
    for agent in AgentTool::ALL {
        let name = agent.binary();
        let auth = matches!(agent, AgentTool::Claude | AgentTool::Codex);
        if want(&format!("tool.{name}")) || (auth && want(&format!("auth.{name}"))) {
            programs.push(name);
        }
    }
    if want("tool.rust") {
        programs.extend(["cargo", "rustc"]);
    }
    programs
}
fn rows(p: &dyn Probe, scope: Scope, want: &dyn Fn(&str) -> bool) -> Vec<Check> {
    let mut out = Vec::new();
    if want("systemd") {
        let systemd = p.pid1().and_then(|pid| {
            if pid.trim() == "systemd" {
                p.user_manager_available()
            } else {
                Ok(false)
            }
        });
        out.push(boolean(
            "systemd",
            systemd,
            Status::Fail,
            "systemd가 켜져 있습니다",
            "WSL에서 systemd가 꺼져 있습니다",
            "/etc/wsl.conf에 [boot] systemd=true를 넣고 wsl --shutdown",
        ));
    }
    if scope != Scope::Launch && want("linger") {
        out.push(boolean(
            "linger",
            p.linger()
                .map(|text| text.lines().any(|line| line.trim() == "Linger=yes")),
            Status::Warn,
            "linger가 켜져 있습니다(사용자 관리자 유지용 보험이며 WSL 종료를 막지는 않습니다)",
            "linger가 꺼져 있습니다(권장, WSL 종료 방지 기능은 아닙니다)",
            "loginctl enable-linger <user>",
        ));
    }
    let path = p.daemon_path();
    if want("tool.tmux") {
        let tmux = p.tmux_version();
        let mut tmux_affected = false;
        out.push(match &tmux {
            Ok(Some(v)) if tmux_at_least(v, (3, 2)) => {
                if scope != Scope::Launch
                    && !tmux_at_least(v, (3, 7))
                    && let Some(pkg) = p.tmux_package_version()
                    && is_ubuntu_lp_2169164_affected(v, &pkg)
                {
                    tmux_affected = true;
                    check(
                        "tool.tmux",
                        Status::Warn,
                        format!(
                            "tmux {}은 제어 모드 비정상 종료(LP #2169164) 영향 버전입니다",
                            pkg.trim()
                        ),
                        Some("sudo apt update && sudo apt install tmux (또는 tmux 3.7 이상 설치)"),
                    )
                } else {
                    check(
                        "tool.tmux",
                        Status::Ok,
                        "tmux 3.2 이상을 사용할 수 있습니다",
                        None,
                    )
                }
            }
            Ok(_) => check(
                "tool.tmux",
                Status::Fail,
                "tmux 3.2 이상이 필요합니다",
                Some("sudo apt install tmux 또는 최신 tmux 설치"),
            ),
            Err(issue) => super::extended::unknown(
                "tool.tmux",
                *issue,
                "sudo apt install tmux 또는 최신 tmux 설치",
            ),
        });
        if scope == Scope::Full
            && let Some(row) = out.last_mut()
        {
            let running = tmux.as_ref().ok().and_then(Option::as_deref);
            row.tool = Some(super::tool_row::tmux(p, &path, running, tmux_affected));
        }
    }
    if scope != Scope::Launch && want("inotify") {
        out.push(match p.inotify_instances() {
            Ok(text) => {
                let inotify = text.trim().parse::<u32>().unwrap_or(0);
                check(
                    "inotify",
                    if inotify >= 512 {
                        Status::Ok
                    } else {
                        Status::Warn
                    },
                    format!("max_user_instances={inotify}"),
                    (inotify < 512).then_some("fs.inotify.max_user_instances를 1024로 설정"),
                )
            }
            Err(issue) => super::extended::unknown(
                "inotify",
                issue,
                "inotify 설정을 읽을 수 있는지 확인하세요",
            ),
        });
    }
    if want("env") {
        out.push(boolean(
            "env",
            p.env_path_valid(),
            Status::Fail,
            "사용자 환경을 잡아 두었습니다",
            "사용자 환경 파일에 유효한 PATH가 없습니다",
            "devbox setup",
        ));
    }
    if scope == Scope::Full && want("env.api_keys") {
        let keys = p.shell_api_key_names();
        if !keys.is_empty() {
            out.push(check(
                "env.api_keys",
                Status::Warn,
                format!(
                    "로그인 셸에만 설정된 API 키 환경 변수({})는 에이전트 작업에 전달되지 않습니다",
                    keys.join(", ")
                ),
                Some("각 에이전트 CLI 로그인(claude, codex, opencode, pi, agy, omp)을 사용하세요"),
            ));
        }
    }
    let tools = std::iter::once("git").chain(
        AgentTool::ALL
            .into_iter()
            .map(AgentTool::binary)
            .chain(["gh", "node", "pnpm"])
            .filter(|_| scope != Scope::Launch),
    );
    for tool in tools {
        if !want(&format!("tool.{tool}")) {
            continue;
        }
        if let Some(agent) = AgentTool::ALL.into_iter().find(|a| a.binary() == tool) {
            if scope == Scope::Full {
                let found = p.agent_command(agent, &path);
                let lookup = p.tool_lookup(tool, &path);
                let mut row = super::agent_tools::tool_check(agent, found.clone(), &lookup);
                if lookup.as_ref().is_ok_and(|l| l.cached) {
                    row.message.push_str(" (캐시된 조회 결과)");
                }
                row.tool = Some(super::tool_row::agent(agent, found, lookup));
                out.push(row);
            }
            continue;
        }
        let mut row = boolean(
            &format!("tool.{tool}"),
            p.which(tool, &path),
            if tool == "git" {
                Status::Fail
            } else {
                Status::Warn
            },
            &format!("{tool} 사용 가능"),
            &format!("{tool}: PATH에서 찾지 못했습니다"),
            if tool == "gh" {
                "PR 만들기를 쓰려면 설치"
            } else {
                "설치했다면 셸 환경 다시 읽기"
            },
        );
        if scope == Scope::Full {
            row.tool = Some(super::tool_row::on_path(p, &path, tool));
        }
        out.push(row);
    }
    if want("hook.binary") {
        out.push(boolean(
            "hook.binary",
            p.hook_executable(),
            Status::Fail,
            "상태 알림 실행 파일 사용 가능",
            "상태 알림 실행 파일을 실행할 수 없습니다",
            "devbox 실행 파일 배치를 확인하세요",
        ));
    }
    if scope != Scope::Launch {
        super::extended::checks(p, scope, want, &mut out);
    }
    out
}
