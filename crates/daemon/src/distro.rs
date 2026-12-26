//! A systemd user service may have no WSL login environment.
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{process::Command, sync::OnceCell};

pub(super) async fn local_distro() -> Option<String> {
    static NAME: OnceCell<String> = OnceCell::const_new();
    NAME.get_or_try_init(|| async {
        resolve(
            std::env::var("WSL_DISTRO_NAME").ok(),
            Path::new("/usr/bin/wslpath"),
        )
        .await
        .ok_or(())
    })
    .await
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
    let output = tokio::time::timeout(
        Duration::from_secs(2),
        Command::new(program)
            .args(["-w", "/"])
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output(),
    )
    .await
    .ok()?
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
        script(r#"exec sleep 10"#);
        assert!(
            tokio::time::timeout(Duration::from_secs(4), resolve(None, &program))
                .await
                .expect("two-second deadline")
                .is_none()
        );
    }
}
