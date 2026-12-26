//! A systemd user service may have no WSL login environment.
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{process::Command, sync::OnceCell};

pub(super) async fn local_distro() -> Option<String> {
    static NAME: OnceCell<String> = OnceCell::const_new();
    cached(&NAME, async {
        resolve(
            std::env::var("WSL_DISTRO_NAME").ok(),
            Path::new("/usr/bin/wslpath"),
        )
        .await
    })
    .await
}

async fn cached(
    cell: &OnceCell<String>,
    lookup: impl Future<Output = Option<String>>,
) -> Option<String> {
    let init = cell.get_or_try_init(|| async { lookup.await.ok_or(()) });
    tokio::time::timeout(Duration::from_secs(2), init)
        .await
        .ok()?
        .ok()
        .cloned()
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && !matches!(name, "." | "..")
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
}

fn distro_of(share: &str) -> Option<String> {
    let name = share
        .strip_prefix(r"\\wsl.localhost\")
        .or_else(|| share.strip_prefix(r"\\wsl$\"))?
        .strip_suffix('\\')?;
    valid_name(name).then(|| name.to_owned())
}

async fn resolve(env: Option<String>, program: &Path) -> Option<String> {
    if let Some(name) = env.filter(|name| valid_name(name)) {
        return Some(name);
    }
    let output = Command::new(program)
        .args(["-w", "/"])
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = std::str::from_utf8(&output.stdout).ok()?;
    distro_of(text.trim_end_matches(['\r', '\n']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_wsl_root_share_names_a_distribution() {
        for share in [r"\\wsl.localhost\Ubuntu\", r"\\wsl$\Ubuntu\"] {
            assert!(distro_of(share).as_deref() == Some("Ubuntu"));
        }
        for share in [
            r"C:\",
            r"\\other\Ubuntu\",
            r"\\wsl$\Ubuntu",
            r"\\wsl$\\",
            r"\\wsl$\..\",
            r"\\wsl$\Ubuntu\home\",
            r"\\wsl$\foo/bar\",
        ] {
            assert!(distro_of(share).is_none());
        }
    }

    #[tokio::test]
    async fn the_distribution_comes_from_the_share_path_when_the_service_has_no_variable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("fixture");
        let program = dir.path().join("wslpath");
        let script = |body: &str| {
            std::fs::write(
                &program,
                format!("#!/bin/sh\n[ \"$*\" = '-w /' ] || exit 1\n{body}\n"),
            )
            .expect("write");
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700))
                .expect("mode");
        };
        script(r#"printf '%s\n' '\\wsl.localhost\Ubuntu\'"#);
        assert!(resolve(None, &program).await.as_deref() == Some("Ubuntu"));
        assert!(resolve(Some("Other".into()), &program).await.as_deref() == Some("Other"));
        script(r#"printf '%s\n' '\\wsl$\Ubuntu\'; exit 1"#);
        assert!(resolve(None, &program).await.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn waiting_for_a_shared_lookup_counts_toward_each_deadline() {
        use std::os::unix::fs::PermissionsExt;
        use std::task::Poll;
        use tokio::time::{advance, resume};
        let dir = tempfile::tempdir().expect("fixture");
        let program = dir.path().join("wslpath");
        std::fs::write(
            &program,
            r#"#!/bin/sh
[ -f "$0.ready" ] || exec sleep infinity
printf '%s\n' '\\wsl$\Ubuntu\'
"#,
        )
        .expect("write");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).expect("mode");
        let cell = OnceCell::new();
        let call = || cached(&cell, resolve(None, &program));
        let mut first = std::pin::pin!(call());
        assert!(futures::poll!(&mut first).is_pending());
        advance(Duration::from_secs(1)).await;
        let mut second = std::pin::pin!(call());
        assert!(futures::poll!(&mut second).is_pending());
        advance(Duration::from_secs(1)).await;
        assert!(matches!(futures::poll!(&mut first), Poll::Ready(None)));
        assert!(futures::poll!(&mut second).is_pending());
        advance(Duration::from_secs(1)).await;
        assert!(matches!(futures::poll!(&mut second), Poll::Ready(None)));
        resume();
        std::fs::write(program.with_extension("ready"), "").expect("ready");
        assert!(call().await.as_deref() == Some("Ubuntu"));
    }
}
