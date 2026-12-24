use crate::adapter::*;
use crate::model::SettingKey;

fn push(writes: &mut Writes, kind: WriteKind) -> (Step, u64) {
    let mut step = Step::default();
    writes.push(&mut step, kind, "line".into());
    let id = step.writes[0].id;
    (step, id)
}

#[test]
fn a_write_is_one_line_with_the_next_id() {
    let mut writes = Writes::default();
    let (first, _) = push(&mut writes, WriteKind::Other);
    assert_eq!(
        first.writes,
        vec![Write {
            id: 1,
            bytes: b"line\n".to_vec()
        }]
    );
    assert_eq!(push(&mut writes, WriteKind::Other).1, 2);
}

fn kinds() -> Vec<(WriteKind, Vec<Event>)> {
    let text = String::new;
    vec![
        (
            WriteKind::Instruction("i".into()),
            vec![Event::Returned {
                instruction: "i".into(),
            }],
        ),
        (
            WriteKind::Answer("r".into()),
            vec![Event::AnswerFailed {
                request: "r".into(),
            }],
        ),
        (
            WriteKind::Interrupt("t".into()),
            vec![Event::InterruptFailed { turn: "t".into() }],
        ),
        (
            WriteKind::Setting(SettingKey::Effort),
            vec![Event::SettingRefused {
                key: SettingKey::Effort,
                message: text(),
            }],
        ),
        (
            WriteKind::Compact,
            vec![Event::CompactFailed { message: text() }],
        ),
        (WriteKind::Other, vec![]),
    ]
}

#[test]
fn a_write_that_reached_the_tool_answers_its_kind() {
    let mut writes = Writes::default();
    let mut all = kinds();
    all.push((WriteKind::Protocol { again: "p".into() }, vec![]));
    for (kind, _) in all {
        let (_, id) = push(&mut writes, kind.clone());
        assert_eq!(writes.wrote(id), Some(kind));
        assert_eq!(writes.wrote(id), None);
    }
}

#[test]
fn a_write_that_did_not_reach_the_tool_is_settled_by_its_kind() {
    let mut writes = Writes::default();
    for (kind, events) in kinds() {
        let (_, id) = push(&mut writes, kind);
        let mut step = Step::default();
        writes.not_written(id, &mut step);
        assert_eq!((step.events, step.writes), (events, vec![]));
        assert_eq!(writes.wrote(id), None);
    }
}

#[test]
fn a_protocol_line_is_written_again_only_once() {
    let mut writes = Writes::default();
    let (_, id) = push(
        &mut writes,
        WriteKind::Protocol {
            again: "again".into(),
        },
    );
    // The second try is remembered over a restart of the daemon.
    let mut step = Step::default();
    writes.not_written(id, &mut step);
    assert_eq!(
        step.writes,
        vec![Write {
            id: id + 1,
            bytes: b"again\n".to_vec()
        }]
    );
    let saved = serde_json::to_string(&writes).expect("save");
    let mut writes: Writes = serde_json::from_str(&saved).expect("load");
    let mut step = Step::default();
    writes.not_written(id + 1, &mut step);
    assert_eq!(step, Step::default());
}

#[test]
fn an_answer_to_a_closed_request_is_no_longer_owed() {
    let mut writes = Writes::default();
    let (_, gone) = push(&mut writes, WriteKind::Answer("r".into()));
    let (_, other) = push(&mut writes, WriteKind::Answer("s".into()));
    writes.closed("r");
    let mut step = Step::default();
    writes.not_written(gone, &mut step);
    assert_eq!(step, Step::default());
    writes.not_written(other, &mut step);
    let failed = Event::AnswerFailed {
        request: "s".into(),
    };
    assert_eq!(step.events, [failed]);
}
