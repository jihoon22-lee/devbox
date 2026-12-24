use crate::adapter::rpc::pipe::{After, Pipe, Why};
use crate::adapter::rpc::settings::{Settings, ToolState, flags, wanted};
use crate::adapter::{Event, Open, Step};
use crate::model::{ReportedSettings, SettingKey};
use serde_json::{Value, json};

const MODEL: &str = "mock/mock-a";
const UNKNOWN: &str = "지금 값을 알 수 없습니다.";

pub(super) fn state(model: &str, effort: Option<&str>) -> ToolState {
    let (provider, id) = model.split_once('/').expect("provider/id");
    serde_json::from_value(json!({
        "model": {"provider": provider, "id": id},
        "thinkingLevel": effort,
    }))
    .expect("a state")
}

fn reported(model: Option<&str>, effort: Option<&str>) -> Event {
    Event::Reported(ReportedSettings {
        model: model.map(str::to_owned),
        effort: effort.map(str::to_owned),
        permission: None,
    })
}

fn refused(key: SettingKey, message: &str) -> Vec<Event> {
    vec![Event::SettingRefused {
        key,
        message: message.to_owned(),
    }]
}

/// The lines of a step without our ids.
fn lines(step: &Step) -> Vec<Value> {
    step.writes
        .iter()
        .map(|write| {
            let mut line: Value = serde_json::from_slice(&write.bytes).expect("JSON");
            line.as_object_mut().expect("an object").remove("id");
            line
        })
        .collect()
}

fn get_state() -> Vec<Value> {
    vec![json!({"type": "get_state"})]
}

fn effort_line(level: &str) -> Vec<Value> {
    vec![json!({"type": "set_thinking_level", "level": level})]
}

fn model_line(provider: &str, id: &str) -> Vec<Value> {
    vec![json!({"type": "set_model", "provider": provider, "modelId": id})]
}

/// A conversation opened with `mock/mock-a` and `medium`.
struct Drive {
    settings: Settings,
    pipe: Pipe,
}

impl Drive {
    fn new() -> Self {
        Self::opened(&state(MODEL, Some("medium")))
    }

    fn opened(state: &ToolState) -> Self {
        let mut settings = Settings::default();
        settings.begin(state);
        Self {
            settings,
            pipe: Pipe::default(),
        }
    }

    fn set(&mut self, key: SettingKey, value: Option<&str>) -> Step {
        let mut step = Step::default();
        let value = value.map(str::to_owned);
        self.settings.set(&mut step, &mut self.pipe, key, value);
        step
    }

    fn changed(&mut self) -> Step {
        let mut step = Step::default();
        self.settings.changed(&mut step, &mut self.pipe);
        step
    }

    fn lost(&mut self) -> Step {
        let mut step = Step::default();
        let why = Why::State { after: After::Lost };
        self.pipe.ask(&mut step, why, "get_state", json!({}));
        step
    }

    fn command(&mut self, asked: &Step) -> Why {
        let line: Value = serde_json::from_slice(&asked.writes[0].bytes).expect("JSON");
        let id = line["id"].as_str().expect("an id");
        self.pipe.answered(id).expect("waits").1
    }

    /// The response to the command of `asked`.
    fn answer(&mut self, asked: &Step, error: Option<&str>) -> Step {
        let why = self.command(asked);
        let mut step = Step::default();
        self.settings
            .answered(&mut step, &mut self.pipe, &why, error);
        step
    }

    /// The response to the `get_state` of `asked`.
    fn told(&mut self, asked: &Step, state: Option<&ToolState>) -> Step {
        let Why::State { after } = self.command(asked) else {
            panic!("not a get_state");
        };
        let mut step = Step::default();
        self.settings.told(&mut step, &mut self.pipe, after, state);
        step
    }
}

#[test]
fn a_state_is_read_as_far_as_needed() {
    let read: ToolState = serde_json::from_value(json!({
        "sessionId": "s", "sessionFile": "/f.jsonl", "messageCount": 3, "isStreaming": true,
        "model": {"provider": "a", "id": "b/c"},
        "thinkingLevel": "high", "configuredThinkingLevel": "auto",
    }))
    .expect("a state");
    assert_eq!(read.session_id, "s");
    assert_eq!(read.session_file.as_deref(), Some("/f.jsonl"));
    assert_eq!((read.message_count, read.is_streaming), (3, true));
    assert_eq!(read.model().as_deref(), Some("a/b/c"));
    assert_eq!(read.effort().as_deref(), Some("auto"));

    for none in [
        json!({}),
        json!({"model": {"provider": "unknown", "id": "unknown"}}),
        json!({"model": {"id": "x"}}),
        json!({"model": 7, "thinkingLevel": 7}),
    ] {
        let read: ToolState = serde_json::from_value(none.clone()).expect("a state");
        assert_eq!((read.model(), read.effort()), (None, None), "{none}");
    }

    let mut settings = Settings::default();
    let told = settings.begin(&state(MODEL, Some("medium")));
    assert_eq!(Event::Reported(told), reported(Some(MODEL), Some("medium")));
}

#[test]
fn a_change_ends_with_what_the_tool_says_it_has() {
    use SettingKey::{Effort, Model, Permission};

    // A change the tool turns down, and one it takes.
    let mut drive = Drive::new();
    let set = drive.set(Model, Some("a/b/c"));
    assert_eq!((lines(&set), set.events.len()), (model_line("a", "b/c"), 0));
    let answer = drive.answer(&set, Some("Model not found: a/b/c"));
    assert_eq!(answer.events, refused(Model, "Model not found: a/b/c"));
    assert!(answer.writes.is_empty());

    let set = drive.set(Model, Some("mock/mock-b"));
    let asked = drive.answer(&set, None);
    assert_eq!((lines(&asked), asked.events.len()), (get_state(), 0));
    let told = drive.told(&asked, Some(&state("mock/mock-b", Some("medium"))));
    assert_eq!(told.events, [reported(Some("mock/mock-b"), Some("medium"))]);
    assert!(told.writes.is_empty());

    // What cannot be written.
    for value in ["b", "/b", "a/"] {
        let set = drive.set(Model, Some(value));
        assert!(set.writes.is_empty(), "{value}");
        let message = "모델은 \"제공자/모델\"로 적으세요.";
        assert_eq!(set.events, refused(Model, message), "{value}");
    }
    let set = drive.set(Permission, Some("always-ask"));
    assert!(set.writes.is_empty());
    assert_eq!(set.events, refused(Permission, ""));

    // The value it already has, and the tool's own setting.
    let mut drive = Drive::new();
    let set = drive.set(Effort, Some("medium"));
    assert_eq!(lines(&set), effort_line("medium"));
    let asked = drive.answer(&set, None);
    let same = state(MODEL, Some("medium"));
    let told = drive.told(&asked, Some(&same));
    assert_eq!(told.events, [reported(Some(MODEL), Some("medium"))]);
    let asked = drive.set(Effort, None);
    assert_eq!((lines(&asked), asked.events.len()), (get_state(), 0));
    let told = drive.told(&asked, Some(&same));
    assert_eq!(told.events, [reported(Some(MODEL), Some("medium"))]);

    // Another value than asked: the earlier one is put back and `off` is never reported.
    let set = drive.set(Effort, Some("bogus"));
    let asked = drive.answer(&set, None);
    let told = drive.told(&asked, Some(&state(MODEL, Some("off"))));
    let message = "이 모델에서 쓸 수 없는 추론 수준입니다: bogus";
    assert_eq!(told.events, refused(Effort, message));
    assert_eq!(lines(&told), effort_line("medium"));
    let asked = drive.answer(&told, None);
    assert_eq!((lines(&asked), asked.events.len()), (get_state(), 0));
    assert_eq!(drive.told(&asked, Some(&same)), Step::default());

    // Putting it back failed: what the tool has is then reported.
    let set = drive.set(Effort, Some("bogus"));
    let asked = drive.answer(&set, None);
    let off = state(MODEL, Some("off"));
    let back = drive.told(&asked, Some(&off));
    let asked = drive.answer(&back, Some("no"));
    assert!(asked.events.is_empty());
    let told = drive.told(&asked, Some(&off));
    assert_eq!(told.events, [reported(Some(MODEL), Some("off"))]);

    // No value instead of the one asked for, and another model.
    let mut drive = Drive::new();
    let set = drive.set(Effort, Some("bogus"));
    let asked = drive.answer(&set, None);
    let told = drive.told(&asked, Some(&state(MODEL, None)));
    assert_eq!(told.events, refused(Effort, message));
    assert_eq!(lines(&told), effort_line("medium"));
    let set = drive.set(Model, Some("mock/mock-b"));
    let asked = drive.answer(&set, None);
    let told = drive.told(&asked, Some(&state("mock/mock-c", Some("medium"))));
    let message = "모델을 바꾸지 못했습니다: mock/mock-b";
    assert_eq!(told.events, refused(Model, message));
    assert_eq!(lines(&told), model_line("mock", "mock-a"));

    // Nothing to put back.
    let mut drive = Drive::opened(&state(MODEL, None));
    let set = drive.set(Effort, Some("high"));
    let asked = drive.answer(&set, None);
    let told = drive.told(&asked, Some(&state(MODEL, None)));
    assert_eq!(told.events.len(), 1);
    assert!(told.writes.is_empty());

    // The same after lines were lost.
    let mut drive = Drive::new();
    drive.set(Effort, Some("high"));
    let lost = drive.lost();
    let step = drive.told(&lost, Some(&off));
    let message = "이 모델에서 쓸 수 없는 추론 수준입니다: high";
    assert_eq!(step.events, refused(Effort, message));
    assert_eq!(lines(&step), effort_line("medium"));

    // The tool's own setting that it does not tell, and a state that cannot be had.
    let mut drive = Drive::new();
    let asked = drive.set(Effort, None);
    let told = drive.told(&asked, Some(&state(MODEL, None)));
    assert_eq!(told.events, refused(Effort, UNKNOWN));
    assert!(told.writes.is_empty());
    let set = drive.set(Model, Some("mock/mock-b"));
    let asked = drive.answer(&set, None);
    let told = drive.told(&asked, None);
    assert_eq!(told.events, refused(Model, UNKNOWN));
    assert!(told.writes.is_empty());

    // Nothing asked: only a difference is reported.
    let asked = drive.changed();
    let told = drive.told(&asked, Some(&same));
    assert_eq!(told, Step::default());
    let asked = drive.changed();
    let told = drive.told(&asked, Some(&off));
    assert_eq!(told.events, [reported(Some(MODEL), Some("off"))]);
    let asked = drive.changed();
    assert_eq!(drive.told(&asked, None), Step::default());
}

#[test]
fn an_older_answer_does_not_refuse_a_change() {
    let mut drive = Drive::new();
    let older = drive.changed();
    let set = drive.set(SettingKey::Effort, Some("high"));
    // It says neither the old value of the waiting setting nor a refusal.
    let told = drive.told(&older, Some(&state(MODEL, Some("off"))));
    assert_eq!(told, Step::default());
    let asked = drive.answer(&set, None);
    let told = drive.told(&asked, Some(&state(MODEL, Some("high"))));
    assert_eq!(told.events, [reported(Some(MODEL), Some("high"))]);

    let mut drive = Drive::new();
    let older = drive.changed();
    let set = drive.set(SettingKey::Effort, Some("high"));
    let told = drive.told(&older, Some(&state("mock/mock-b", Some("off"))));
    assert_eq!(told.events, [reported(Some("mock/mock-b"), None)]);
    let asked = drive.answer(&set, None);
    // The earlier effort was not overwritten, so it is what is put back.
    let told = drive.told(&asked, Some(&state("mock/mock-b", Some("off"))));
    assert_eq!(lines(&told), effort_line("medium"));

    // A failed one does not either.
    let mut drive = Drive::new();
    let older = drive.changed();
    let set = drive.set(SettingKey::Effort, Some("high"));
    assert_eq!(drive.told(&older, None), Step::default());
    let answer = drive.answer(&set, Some("no"));
    assert_eq!(answer.events, refused(SettingKey::Effort, "no"));
}

#[test]
fn a_change_of_the_tool_is_asked_about_once() {
    let mut drive = Drive::new();
    let asked = drive.changed();
    assert_eq!(lines(&asked), get_state());
    assert_eq!(drive.changed(), Step::default());
    let told = drive.told(&asked, Some(&state(MODEL, Some("medium"))));
    assert_eq!(told, Step::default());
    assert_eq!(lines(&drive.changed()), get_state());
}

#[test]
fn a_change_that_did_not_arrive_waits_for_nothing() {
    let mut drive = Drive::new();
    let set = drive.set(SettingKey::Effort, Some("high"));
    let mut step = Step::default();
    drive.pipe.not_written(set.writes[0].id, &mut step);
    assert_eq!(step.events, refused(SettingKey::Effort, ""));
    drive.settings.forget();
    let mut step = Step::default();
    let off = state(MODEL, Some("off"));
    drive
        .settings
        .told(&mut step, &mut drive.pipe, After::Set, Some(&off));
    assert_eq!(step.events, [reported(Some(MODEL), Some("off"))]);
    assert!(step.writes.is_empty());
}

#[test]
fn what_was_chosen_goes_before_what_was_said() {
    let cases = [
        (Some("p/chosen"), Some("p/told"), Some("p/chosen")),
        (None, Some("p/told"), Some("p/told")),
        (None, None, None),
        (Some("-x"), None, None),
        (None, Some("-x"), None),
        (Some("-x"), Some("p/told"), None),
    ];
    for (chosen, told, expected) in cases {
        let owned = |value: Option<&str>| value.map(str::to_owned);
        let mut open = Open::default();
        open.settings.model = owned(chosen);
        open.reported.model = owned(told);
        assert_eq!(wanted(&open), (expected, None), "model {chosen:?} {told:?}");
        let mut open = Open::default();
        open.settings.effort = owned(chosen);
        open.reported.effort = owned(told);
        assert_eq!(
            wanted(&open),
            (None, expected),
            "effort {chosen:?} {told:?}"
        );
    }
    let mut open = Open::default();
    assert!(flags(&open).is_empty());
    open.settings.model = Some("p/m".into());
    open.reported.effort = Some("low".into());
    assert_eq!(flags(&open), ["--model", "p/m", "--thinking", "low"]);
}

/// One change in the order the tools say it: the notice, then the response. `between` runs after
/// the change is settled, while the question asked after the response is still unanswered.
fn changes_in_a_row(first: (SettingKey, &str), second: (SettingKey, &str)) {
    let mut drive = Drive::new();
    let (mut model, mut effort) = (MODEL.to_owned(), "medium".to_owned());
    let mut pending: Option<(Step, ToolState)> = None;
    for (key, value) in [first, second] {
        match key {
            SettingKey::Model => model = value.to_owned(),
            _ => effort = value.to_owned(),
        }
        let now = || state(&model, Some(&effort));
        let set = drive.set(key, Some(value));
        if let Some((older, then)) = pending.take() {
            let told = drive.told(&older, Some(&then));
            assert_eq!(told, Step::default(), "{value}: an older answer");
        }
        let notice = drive.changed();
        let asked = drive.answer(&set, None);
        let told = drive.told(&notice, Some(&now()));
        let expected = [reported(Some(&model), Some(&effort))];
        assert_eq!(told.events, expected, "{value}");
        pending = Some((asked, now()));
    }
    let (older, then) = pending.expect("two changes");
    assert_eq!(drive.told(&older, Some(&then)), Step::default());
}

#[test]
fn the_next_change_is_not_ended_by_an_answer_to_the_one_before() {
    use SettingKey::{Effort, Model};
    changes_in_a_row((Effort, "high"), (Effort, "low"));
    changes_in_a_row((Effort, "high"), (Model, "mock/mock-b"));
    changes_in_a_row((Model, "mock/mock-b"), (Effort, "low"));
}

#[test]
fn a_question_of_a_loss_asked_before_a_change_does_not_refuse_it() {
    let mut drive = Drive::new();
    let lost = drive.lost();
    let set = drive.set(SettingKey::Effort, Some("high"));
    let told = drive.told(&lost, Some(&state(MODEL, Some("medium"))));
    assert_eq!(told, Step::default());
    let asked = drive.answer(&set, None);
    let told = drive.told(&asked, Some(&state(MODEL, Some("high"))));
    assert_eq!(told.events, [reported(Some(MODEL), Some("high"))]);
}

#[test]
fn what_the_tool_keeps_after_a_refusal_is_reported() {
    use SettingKey::{Effort, Model};
    // No earlier effort to put back.
    let mut drive = Drive::opened(&state(MODEL, None));
    let set = drive.set(Effort, Some("max"));
    let asked = drive.answer(&set, None);
    let told = drive.told(&asked, Some(&state(MODEL, Some("off"))));
    let message = "이 모델에서 쓸 수 없는 추론 수준입니다: max";
    let mut events = refused(Effort, message);
    events.push(reported(Some(MODEL), Some("off")));
    assert_eq!((told.events, told.writes), (events, vec![]));

    // The tool's own setting has no value, and the same answer has another model.
    let mut drive = Drive::new();
    let asked = drive.set(Effort, None);
    let told = drive.told(&asked, Some(&state("mock/mock-b", None)));
    let mut events = refused(Effort, UNKNOWN);
    events.push(reported(Some("mock/mock-b"), None));
    assert_eq!(told.events, events);

    // A model was held back while the change waited, and then the change is turned down.
    let mut drive = Drive::new();
    let older = drive.changed();
    let set = drive.set(Model, Some("mock/nope"));
    let fallen = state("mock/mock-b", Some("medium"));
    assert_eq!(drive.told(&older, Some(&fallen)), Step::default());
    let answer = drive.answer(&set, Some("Model not found"));
    assert_eq!(answer.events, refused(Model, "Model not found"));
    assert_eq!(lines(&answer), get_state());
    let told = drive.told(&answer, Some(&fallen));
    assert_eq!(told.events, [reported(Some("mock/mock-b"), Some("medium"))]);

    // Nothing was held back: nothing to ask.
    let set = drive.set(Model, Some("mock/nope"));
    assert!(drive.answer(&set, Some("no")).writes.is_empty());
}

#[test]
fn a_lost_answer_does_not_silence_later_notices() {
    let mut drive = Drive::new();
    // Its answer never comes.
    drive.changed();
    let lost = drive.lost();
    drive.told(&lost, Some(&state(MODEL, Some("medium"))));
    assert_eq!(lines(&drive.changed()), get_state());
}
