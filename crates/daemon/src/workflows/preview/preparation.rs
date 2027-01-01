//! Show the same kind of consent information for profiles with a custom id
//! as for a built-in profile. The id is a user choice, not a permission mode.
use super::*;
use devbox_agents::profile::Hooks;
use devbox_secrets::mask::Known;

fn rights(hooks: Hooks) -> &'static str {
    match hooks {
        Hooks::Pi => {
            "Pi에는 실행 전에 묻는 방식이 없습니다. 이 PC의 파일과 네트워크를 묻지 않고 씁니다."
        }
        Hooks::None => {
            "등록한 ACP 도구의 설정을 따릅니다. Devbox에는 도구가 직접 묻는 요청만 보입니다."
        }
        Hooks::Claude => "Claude Code 대화에서 허용한 설정과 명령의 적용 가능한 권한을 사용합니다.",
        _ => "도구의 대화 기본 권한과 승인한 폴더 설정을 사용합니다.",
    }
}

fn commands(known: &Known, setup: &[String], copy: &[String]) -> R<String> {
    let mut lines = vec![format!(
        "준비 명령 {}개 · 복사 규칙 {}개",
        setup.len(),
        copy.len()
    )];
    let mut masked = false;
    for (kind, values) in [("복사", copy), ("준비", setup)] {
        for (i, text) in values.iter().enumerate() {
            if text.len() > 2048 {
                return Err(WorkflowError::Limit.into());
            }
            let safe = crate::secret_routes::mask_plain(known, text);
            masked |= safe.count != 0 || safe.text != *text;
            lines.push(format!("{kind} {} · {}", i + 1, safe.text));
        }
    }
    if masked {
        lines.push(
            "비밀 값 또는 제어 문자를 가렸습니다. 실행에는 프로젝트의 원래 설정을 사용합니다."
                .into(),
        );
    }
    Ok(lines.join("\n"))
}

pub(super) async fn describe(
    s: &Services,
    target: &StartBinding,
    step: &WorkflowStep,
    binding: &mut WorkflowBinding,
) -> R<()> {
    let A::Agent {
        project_id,
        profile,
        base_branch,
        ..
    } = &step.action
    else {
        return Err(WorkflowError::InvalidInput.into());
    };
    let tool = s
        .agents
        .profiles()
        .items
        .into_iter()
        .find(|p| p.id == *profile)
        .ok_or(WorkflowError::NotReady)?;
    let setup = s
        .projects
        .setup_snapshot(project_id)
        .await
        .map_err(|_| WorkflowError::NotReady)?;
    if setup.digest() != target.config_digest()
        || setup.canonical_path() != target.path()
        || setup.setup().len() != target.setup_count() as usize
        || setup.copy().len() != target.copy_count() as usize
    {
        return Err(WorkflowError::Changed.into());
    }
    binding.permission = Some(rights(tool.hooks).into());
    let copy = if base_branch.is_some() {
        setup.copy()
    } else {
        &[]
    };
    let known = s
        .secrets
        .known()
        .await
        .map_err(|_| WorkflowError::Sensitive)?;
    let summary = commands(&known, setup.setup(), copy)?;
    binding.detail = format!("{} · 기준 {}\n{summary}", target.program(), target.base());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn profile_rights_and_masked_setup_are_visible_in_the_review() {
        let home = tempfile::tempdir().expect("fixture");
        let s = crate::build_services_for_test(home.path());
        let known = s.secrets.known().await.expect("empty store");
        let token = format!("ghp_{}", "x".repeat(26));
        let detail = commands(
            &known,
            &[format!("env SET={token} prepare")],
            &["local.txt".into()],
        )
        .expect("setup");
        assert!(
            detail.contains("local.txt")
                && detail.contains("prepare")
                && detail.contains("가렸습니다")
        );
        assert!(!detail.contains(&token));
        assert!(rights(Hooks::Pi).contains("묻지 않고"));
        assert!(rights(Hooks::None).contains("ACP"));
    }
}
