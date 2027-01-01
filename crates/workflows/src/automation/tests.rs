use super::*;
use uuid::Uuid;

fn at_time() -> AutomationRequest {
    AutomationRequest {
        id: Uuid::new_v4().to_string(),
        scope: AutomationScope::Task {
            task: "target".into(),
            instruction: "확인".into(),
            trigger: AutomationTrigger::AtTime {},
        },
        not_before_ms: Some(2_000),
        expires_ms: 1_000 + DAY_MS,
        max_calls: 1,
        allow_transfer: false,
    }
}

#[test]
fn a_clock_trigger_cannot_be_implicit_retrospective_or_outlive_its_grant() {
    let mut p = at_time();
    assert!(p.validate(1_000).is_ok());
    for t in [None, Some(1_000), Some(999), Some(p.expires_ms)] {
        p.not_before_ms = t;
        assert!(p.validate(1_000).is_err());
    }
    p = at_time();
    p.expires_ms += 1;
    assert!(p.validate(1_000).is_err());
    p = at_time();
    p.max_calls = 2;
    assert!(p.validate(1_000).is_err());
}

#[test]
fn approval_of_a_specific_request_does_not_allow_other_steps_or_a_raw_command() {
    let mut p = at_time();
    if let AutomationScope::Task { instruction, .. } = &mut p.scope {
        *instruction = "  /run".into();
    }
    assert!(p.validate(1_000).is_err());
    p.scope = AutomationScope::Workflow {
        run: Uuid::new_v4().to_string(),
        change: 1,
        steps: vec!["x".into(), "x".into()],
    };
    assert!(p.validate(1_000).is_err());
    let mut raw = serde_json::to_value(at_time()).expect("payload");
    raw["scope"]["permission"] = "bypass".into();
    assert!(serde_json::from_value::<AutomationRequest>(raw).is_err());
}

#[test]
fn a_run_cannot_request_an_unbounded_budget_or_grant_unknown_permissions() {
    let mut p = at_time();
    p.scope = AutomationScope::Workflow {
        run: Uuid::new_v4().to_string(),
        change: 1,
        steps: vec!["first".into()],
    };
    for allowed in 1..=3 {
        p.max_calls = allowed;
        assert!(p.validate(1_000).is_ok());
    }
    for forbidden in [0, 4, u32::MAX] {
        p.max_calls = forbidden;
        assert!(p.validate(1_000).is_err());
    }
    let mut raw = serde_json::to_value(at_time()).expect("payload");
    raw["external"] = true.into();
    assert!(serde_json::from_value::<AutomationRequest>(raw).is_err());
}

#[test]
fn a_declined_or_uncertain_receipt_cannot_be_silently_reapproved_or_redirected() {
    use crate::{WorkflowAction as A, WorkflowDefinition, WorkflowStep, new_run};
    let p = at_time();
    let mut r = new_run(
        p.id.clone(),
        WorkflowDefinition {
            id: p.id.clone(),
            name: "조건".into(),
            version: 1,
            steps: vec![WorkflowStep {
                id: "follow".into(),
                label: "추가 안내".into(),
                needs: vec![],
                action: A::FollowUp {
                    task: "target".into(),
                    instruction: "확인".into(),
                    share: vec![],
                },
            }],
        },
        vec![],
        1_000,
    );
    assert!(p.check_run(&r).is_ok());
    for s in [
        StepState::Failure,
        StepState::Unconfirmed,
        StepState::Running,
        StepState::Success,
    ] {
        r.steps[0].state = s;
        assert!(p.check_run(&r).is_err());
    }
    r.steps[0].state = StepState::Awaiting;
    if let A::FollowUp { task, .. } = &mut r.definition.steps[0].action {
        *task = "elsewhere".into();
    }
    assert!(p.check_run(&r).is_err());
}

#[test]
fn sharing_needs_explicit_consent_and_user_confirmations_stay_manual() {
    use crate::{
        WorkflowAction as A, WorkflowDefinition, WorkflowEdge, WorkflowStep, WorkflowWhen, new_run,
    };
    let mut p = at_time();
    let mut r = new_run(
        Uuid::new_v4().to_string(),
        WorkflowDefinition {
            id: Uuid::new_v4().to_string(),
            name: "확인".into(),
            version: 1,
            steps: vec![
                WorkflowStep {
                    id: "review".into(),
                    label: "검토".into(),
                    needs: vec![],
                    action: A::Confirm {
                        question: "계속할까요?".into(),
                    },
                },
                WorkflowStep {
                    id: "next".into(),
                    label: "다음".into(),
                    needs: vec![WorkflowEdge {
                        step: "review".into(),
                        on: WorkflowWhen::Success,
                    }],
                    action: A::Agent {
                        project_id: "proj".into(),
                        profile: "codex".into(),
                        instruction: "검토".into(),
                        base_branch: None,
                        share: vec!["review".into()],
                    },
                },
            ],
        },
        vec![],
        1_000,
    );
    p.scope = AutomationScope::Workflow {
        run: r.id.clone(),
        change: r.change,
        steps: vec!["next".into()],
    };
    assert!(p.check_run(&r).is_err());
    p.allow_transfer = true;
    assert!(p.check_run(&r).is_ok());
    r.change += 1;
    assert!(p.check_run(&r).is_err());
    p.scope = AutomationScope::Workflow {
        run: r.id.clone(),
        change: r.change,
        steps: vec!["review".into()],
    };
    assert!(p.check_run(&r).is_err());
}
