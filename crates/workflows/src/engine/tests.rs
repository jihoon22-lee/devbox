use super::*;
use WorkflowAction as A;
use WorkflowWhen::{Failure, Settled, Success, Unknown};

fn step(key: &str, needs: &[(&str, WorkflowWhen)], action: A) -> WorkflowStep {
    WorkflowStep {
        id: key.into(),
        label: key.into(),
        needs: needs
            .iter()
            .map(|(name, on)| WorkflowEdge {
                step: (*name).into(),
                on: *on,
            })
            .collect(),
        action,
    }
}
fn ask() -> A {
    A::Confirm {
        question: "민감한 질문".into(),
    }
}
fn graph(steps: Vec<WorkflowStep>) -> WorkflowDefinition {
    WorkflowDefinition {
        id: uuid::Uuid::new_v4().to_string(),
        name: "검토".into(),
        version: 1,
        steps,
    }
}
fn start(steps: Vec<WorkflowStep>) -> WorkflowRun {
    let d = graph(steps);
    validate(&d).expect("valid graph");
    new_run(uuid::Uuid::new_v4().to_string(), d, vec![], 1)
}

#[test]
fn conditional_cycles_duplicate_edges_and_incompatible_ancestors_are_rejected() {
    let cycle = graph(vec![
        step("root", &[], ask()),
        step("x", &[("y", Failure)], ask()),
        step("y", &[("x", Unknown)], ask()),
    ]);
    assert!(matches!(validate(&cycle), Err(WorkflowError::Cycle)));
    for invalid in [
        step("other", &[("one", Success), ("one", Settled)], ask()),
        step(
            "other",
            &[("one", Success)],
            A::Branch {
                source: "one".into(),
            },
        ),
        step(
            "other",
            &[("one", Settled)],
            A::Branch {
                source: "two".into(),
            },
        ),
        step(
            "other",
            &[("one", Success)],
            A::Record {
                share: vec!["two".into()],
            },
        ),
        step(
            "other",
            &[("one", Success)],
            A::Record {
                share: vec!["one".into(), "one".into()],
            },
        ),
        step("other", &[("one", Success), ("relay", Failure)], ask()),
    ] {
        let d = graph(vec![
            step("one", &[], ask()),
            step("two", &[], ask()),
            step(
                "relay",
                &[("one", Settled)],
                A::Branch {
                    source: "one".into(),
                },
            ),
            invalid,
        ]);
        assert!(validate(&d).is_err());
    }
}

#[test]
fn agent_test_requires_the_same_successful_worktree_even_through_a_branch() {
    let mut d = graph(vec![
        step(
            "agent",
            &[],
            A::Agent {
                project_id: "프로젝트".into(),
                base_branch: Some("dev/topic".into()),
                profile: "codex".into(),
                instruction: "수정".into(),
                share: vec![],
            },
        ),
        step(
            "relay",
            &[("agent", Settled)],
            A::Branch {
                source: "agent".into(),
            },
        ),
        step(
            "check",
            &[("relay", Success)],
            A::Check {
                project_id: "프로젝트".into(),
                definition: "[agent] test".into(),
                agent_step: Some("agent".into()),
            },
        ),
    ]);
    validate(&d).expect("same source");
    d.steps[2].needs[0].on = Settled;
    assert!(validate(&d).is_err());
    d.steps[2].needs[0].on = Success;
    for (project, definition, source) in [
        ("other", "[agent] test", Some("agent")),
        ("프로젝트", "[agent] test", None),
        ("프로젝트", "build", Some("agent")),
        ("프로젝트", "[agent] test", Some("relay")),
    ] {
        d.steps[2].action = A::Check {
            project_id: project.into(),
            definition: definition.into(),
            agent_step: source.map(str::to_owned),
        };
        assert!(validate(&d).is_err());
    }
}

#[test]
fn agent_and_followup_use_line_feeds_only_while_questions_keep_their_layout() {
    for text in ["a\tb", "a\rb", "a\r\nb", "a\nb"] {
        for action in [
            A::FollowUp {
                task: "t".into(),
                instruction: text.into(),
                share: vec![],
            },
            A::Agent {
                project_id: "p".into(),
                base_branch: None,
                profile: "p".into(),
                instruction: text.into(),
                share: vec![],
            },
        ] {
            assert_eq!(
                validate(&graph(vec![step("one", &[], action)])).is_ok(),
                text == "a\nb"
            );
        }
        validate(&graph(vec![step(
            "ask",
            &[],
            A::Confirm {
                question: text.into(),
            },
        )]))
        .expect("question");
    }
}

#[test]
fn only_a_step_that_starts_a_task_must_also_fit_the_task_title() {
    let mut draft = graph(vec![step(
        "first",
        &[],
        A::Agent {
            project_id: "p".into(),
            base_branch: None,
            profile: "p".into(),
            instruction: "do the work".into(),
            share: vec![],
        },
    )]);
    draft.steps[0].label = "a".repeat(120);
    validate(&draft).expect("at the task title limit");
    draft.steps[0].label.push('b');
    assert!(validate(&draft).is_err());
    draft.steps[0].label = "a".repeat(119) + "🧰";
    validate(&draft).expect("one supplementary character");
    draft.steps[0].label.push('b');
    assert!(validate(&draft).is_err());
    draft.steps[0].action = ask();
    validate(&draft).expect("no task title");
    draft.steps[0].label = "가".repeat(67);
    assert!(validate(&draft).is_err());
}

#[test]
fn instructions_are_fixed_text_and_followups_cannot_repeat_a_destination() {
    let action = |text: &str| A::FollowUp {
        task: "task-id".into(),
        instruction: text.into(),
        share: vec![],
    };
    for text in [
        "",
        "\n  ",
        "\u{feff} /command",
        "  /reset",
        "x\u{202e}",
        "a\0b",
        &"a".repeat(16 * 1024 + 1),
    ] {
        assert!(validate(&graph(vec![step("first", &[], action(text))])).is_err());
    }
    let repeated = graph(vec![
        step("one", &[], action("hello")),
        step("two", &[("one", Success)], action("again")),
    ]);
    assert!(validate(&repeated).is_err());
    let mut big = graph(vec![step("one", &[], ask())]);
    big.name = "가".repeat(67);
    assert!(matches!(validate(&big), Err(WorkflowError::Limit)));
}

#[test]
fn outcome_relays_quiesce_in_definition_order_and_skip_unselected_data() {
    let mut run = start(vec![
        step(
            "record",
            &[("fix", Success)],
            A::Record {
                share: vec!["fix".into(), "first".into()],
            },
        ),
        step("fix", &[("relay", Failure)], ask()),
        step("accept", &[("relay", Success)], ask()),
        step(
            "relay",
            &[("first", Settled)],
            A::Branch {
                source: "first".into(),
            },
        ),
        step("first", &[], ask()),
    ]);
    run.steps[4].state = StepState::Failure;
    run.steps[4].detail = Some("private detail".into());
    settle(&mut run);
    assert_eq!(run.steps[1].state, StepState::Awaiting);
    assert_eq!(run.steps[2].state, StepState::Skipped);
    run.steps[1].state = StepState::Success;
    settle(&mut run);
    assert_eq!(run.state, WorkflowState::Completed);
    let draft = run.steps[0].draft.as_deref().expect("record");
    for text in ["first", "fix", "성공", "실패"] {
        assert!(draft.contains(text));
    }
    for text in ["relay", "accept", "private detail", "민감한 질문"] {
        assert!(!draft.contains(text));
    }
    let text = shared(&run, &["first".into(), "first".into(), "accept".into()]);
    assert_eq!(text.lines().count(), 1);
    assert!(!text.contains("accept"));
}

#[test]
fn independent_failures_unknowns_and_unconfirmed_receipts_never_count_as_success() {
    let mut run = start(vec![
        step("gate", &[], A::Parallel {}),
        step(
            "task",
            &[("gate", Success)],
            A::Wait {
                target: WorkflowWait::Task {
                    id: "target".into(),
                },
            },
        ),
        step(
            "run",
            &[("gate", Success)],
            A::Wait {
                target: WorkflowWait::Run {
                    id: "runtime".into(),
                },
            },
        ),
        step("repair", &[("task", Failure)], ask()),
        step(
            "note",
            &[("run", Unknown)],
            A::Record {
                share: vec!["run".into()],
            },
        ),
    ]);
    assert_eq!(run.steps[1].task.as_deref(), Some("target"));
    assert_eq!(run.steps[2].run_id.as_deref(), Some("runtime"));
    run.state = WorkflowState::Paused;
    run.steps[1].state = StepState::Failure;
    settle(&mut run);
    assert_eq!(run.steps[3].state, StepState::Pending);
    run.state = WorkflowState::Active;
    run.steps[2].state = StepState::Unconfirmed;
    settle(&mut run);
    assert_eq!(run.state, WorkflowState::Unconfirmed);
    assert_eq!(run.steps[4].state, StepState::Pending);
    run.state = WorkflowState::Active;
    run.steps[2].state = StepState::Unknown;
    settle(&mut run);
    run.steps[3].state = StepState::Success;
    settle(&mut run);
    assert_eq!(run.state, WorkflowState::Failed);
    assert!(
        run.steps[4]
            .draft
            .as_deref()
            .expect("draft")
            .contains("runtime")
    );
}
