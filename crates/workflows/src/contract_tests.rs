use super::*;

fn manual(id: &str, needs: &[&str]) -> WorkflowStep {
    WorkflowStep {
        id: id.into(),
        label: id.into(),
        needs: needs
            .iter()
            .map(|step| WorkflowEdge {
                step: (*step).into(),
                on: WorkflowWhen::Success,
            })
            .collect(),
        action: WorkflowAction::Confirm {
            question: "검토했나요?".into(),
        },
    }
}

#[test]
fn cyclic_definition_cannot_be_saved_even_if_the_cycle_is_not_the_entry_point() {
    let draft = WorkflowDefinition {
        id: uuid::Uuid::new_v4().to_string(),
        version: 0,
        name: "review".into(),
        steps: vec![
            manual("root", &[]),
            manual("a", &["b"]),
            manual("b", &["a", "root"]),
        ],
    };
    assert!(matches!(validate(&draft), Err(WorkflowError::Cycle)));
}

#[test]
fn a_prerequisite_failure_does_not_release_the_success_branch() {
    let graph = WorkflowDefinition {
        id: uuid::Uuid::new_v4().to_string(),
        version: 1,
        name: "check".into(),
        steps: vec![
            manual("root", &[]),
            manual("accept", &["root"]),
            WorkflowStep {
                needs: vec![WorkflowEdge {
                    step: "root".into(),
                    on: WorkflowWhen::Failure,
                }],
                ..manual("diagnose", &[])
            },
        ],
    };
    let mut run = new_run(uuid::Uuid::new_v4().to_string(), graph, vec![], 10);
    run.steps[0].state = StepState::Failure;
    settle(&mut run);
    assert_eq!(run.steps[1].state, StepState::Skipped);
    assert_eq!(run.steps[2].state, StepState::Awaiting);
}
