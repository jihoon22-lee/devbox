//! Opening with the chosen model, effort and permission, and changing them.

mod changes;

use super::Part;
use super::open_tests::{Talk, answered};
use super::replay::{ANTIGRAVITY, replay_with};
use crate::adapter::antigravity::{Antigravity, SKIP};
use crate::adapter::opencode::OpenCode;
use crate::adapter::*;
use crate::model::{
    ChatItemBody, ChatModel, NoticeCode, NoticeLevel, ReportedPermission, ReportedSettings,
};
use serde_json::{Value, json};

impl Talk {
    /// The reply to the opening request or to a set. Only a new conversation gets an id.
    fn options(&mut self, options: &[Value]) {
        let mut reply = json!({"configOptions": options});
        if self.asked() == "session/new" {
            reply["sessionId"] = json!("n1");
        }
        self.reply(reply);
    }

    fn refuse(&mut self) {
        self.error(-32602, "no");
    }

    /// The options set so far.
    fn set(&self) -> Vec<(&str, &str)> {
        self.written
            .iter()
            .filter(|line| line["method"] == "session/set_config_option")
            .map(|line| {
                let params = &line["params"];
                let id = params["configId"].as_str().expect("an id");
                (id, params["value"].as_str().expect("a value"))
            })
            .collect()
    }

    fn reported(&self) -> &ReportedSettings {
        let reported = self.events.iter().find_map(|event| match event {
            Event::Reported(reported) => Some(reported),
            _ => None,
        });
        reported.expect("Reported")
    }

    fn models(&self) -> Option<&Vec<ChatModel>> {
        self.events.iter().rev().find_map(|event| match event {
            Event::Models(models) => Some(models),
            _ => None,
        })
    }

    fn opened(&self) -> bool {
        self.events
            .iter()
            .any(|event| matches!(event, Event::Opened { .. }))
    }

    fn failed(&self) -> bool {
        let other = Event::OpenFailed(OpenFailure::OtherSettings);
        self.events.contains(&other) && !self.opened()
    }
}

/// Up to the reply to `session/new` or `session/resume`.
fn start(part: &'static dyn Part, mut open: Open) -> Talk {
    open.folder = "/w".into();
    open.generation = 1;
    let mut talk = answered(part, open);
    if talk.written.last().expect("a request")["method"] == "session/list" {
        talk.reply(json!({"sessions": []}));
    }
    talk
}

fn option(id: &str, category: &str, now: &str, values: &[&str]) -> Value {
    let options: Vec<Value> = values
        .iter()
        .map(|value| json!({"value": value, "name": value.to_uppercase()}))
        .collect();
    json!({"id": id, "category": category, "currentValue": now, "options": options})
}

fn model(now: &str) -> Value {
    option("model", "model", now, &["m1", "m2"])
}

fn effort(now: &str) -> Value {
    option("effort", "thought_level", now, &["low", "high"])
}

fn mode(now: &str) -> Value {
    let values = ["build", "plan", "yolo", "default", "accept-edits"];
    option("mode", "mode", now, &values)
}

fn choosing(model: Option<&str>, effort: Option<&str>, permission: Option<&str>) -> Open {
    let mut open = Open::default();
    open.settings.model = model.map(str::to_owned);
    open.settings.effort = effort.map(str::to_owned);
    open.settings.permission = permission.map(str::to_owned);
    open
}

fn permission(value: Option<&str>, detail: &str) -> Option<ReportedPermission> {
    Some(ReportedPermission {
        value: value.map(str::to_owned),
        detail: detail.into(),
    })
}

#[test]
fn chosen_values_are_set_one_by_one() {
    let mut talk = start(&OpenCode, choosing(Some("m2"), Some("high"), None));
    talk.options(&[model("m1"), effort("low"), mode("build")]);
    assert_eq!(talk.set(), [("model", "m2")]);
    assert!(!talk.opened());
    talk.options(&[model("m2"), effort("low"), mode("build")]);
    assert_eq!(talk.set(), [("model", "m2"), ("effort", "high")]);
    assert!(!talk.opened());
    talk.options(&[model("m2"), effort("high"), mode("build")]);
    assert_eq!(talk.set().len(), 2);
    assert!(talk.opened());
    let reported = ReportedSettings {
        model: Some("m2".into()),
        effort: Some("high".into()),
        permission: permission(None, "BUILD"),
    };
    assert_eq!(talk.reported(), &reported);
    let sent = &talk.written[2]["params"];
    assert_eq!(sent["sessionId"], "n1");
    // The efforts of a model are kept once they were seen.
    let models = talk.models().expect("models");
    assert_eq!(models[0].efforts, ["low", "high"]);
    assert_eq!(models[1].efforts, ["low", "high"]);
    assert_eq!((models[0].is_default, models[1].is_default), (true, false));
}

#[test]
fn a_model_that_is_gone_stops_the_opening() {
    let open = || choosing(Some("m2"), None, None);
    let mut talk = start(&OpenCode, open());
    talk.options(&[model("m1")]);
    talk.refuse();
    assert!(talk.failed(), "{:?}", talk.events);
    let mut talk = start(&OpenCode, open());
    talk.options(&[model("m1")]);
    talk.options(&[model("m1")]);
    assert!(talk.failed());
    // Without the option there is nothing to set.
    let mut talk = start(&OpenCode, open());
    talk.options(&[effort("low")]);
    assert!(talk.failed());
    assert_eq!(talk.set(), []);
}

#[test]
fn an_effort_the_model_lacks_is_given_up_and_told() {
    let lacks = "이 모델은 추론 수준 max을(를) 제공하지 않아 low(으)로 이어 갑니다.";
    let none = "이 모델은 추론 수준을 고를 수 없어 max 없이 이어 갑니다.";
    let notice = |text: &str| {
        Event::Item(ItemUpdate {
            key: "g1-x1".into(),
            turn: None,
            open: false,
            body: ChatItemBody::Notice {
                level: NoticeLevel::Info,
                code: NoticeCode::Tool,
                text: text.into(),
            },
        })
    };
    let given_up = |talk: &Talk, text: &str| {
        let at = |wanted: &dyn Fn(&Event) -> bool| talk.events.iter().position(wanted);
        let opened = at(&|event| matches!(event, Event::Opened { .. })).expect("Opened");
        assert!(matches!(talk.events[opened + 1], Event::Reported(_)));
        assert_eq!(
            talk.events[opened + 2..],
            [notice(text), Event::Features(OpenCode.features())]
        );
    };
    // Not in the list: not even asked for.
    let mut talk = start(&OpenCode, choosing(None, Some("max"), None));
    talk.options(&[model("m1"), effort("low")]);
    assert_eq!(talk.set(), []);
    given_up(&talk, lacks);
    let mut talk = start(&OpenCode, choosing(None, Some("max"), None));
    talk.options(&[model("m1")]);
    assert_eq!(talk.set(), []);
    given_up(&talk, none);
    // Refused, or answered with another value.
    let high = "이 모델은 추론 수준 high을(를) 제공하지 않아 low(으)로 이어 갑니다.";
    for refused in [true, false] {
        let mut talk = start(&OpenCode, choosing(None, Some("high"), None));
        talk.options(&[model("m1"), effort("low")]);
        match refused {
            true => talk.refuse(),
            false => talk.options(&[model("m1"), effort("low")]),
        }
        given_up(&talk, high);
    }
    // Not choosing one loses nothing.
    let mut talk = start(&OpenCode, choosing(None, Some("default"), None));
    talk.options(&[model("m1")]);
    assert!(talk.opened());
    assert!(!talk.events.iter().any(|e| matches!(e, Event::Item(_))));
}

#[test]
fn a_reopened_conversation_gets_its_last_values_back() {
    let resumed = |permission: Option<&str>| {
        let mut open = choosing(None, None, permission);
        open.conversation = Some(Conversation {
            id: "c1".into(),
            used: true,
        });
        open.reported.model = Some("m2".into());
        open.reported.effort = Some("high".into());
        open
    };
    let mut talk = start(&Antigravity, resumed(Some("accept-edits")));
    talk.options(&[model("m1"), effort("low"), mode("default")]);
    talk.options(&[model("m2"), effort("low"), mode("default")]);
    talk.options(&[model("m2"), effort("high"), mode("default")]);
    talk.options(&[model("m2"), effort("high"), mode("accept-edits")]);
    let set = [
        ("model", "m2"),
        ("effort", "high"),
        ("mode", "accept-edits"),
    ];
    assert_eq!(talk.set(), set);
    assert!(talk.opened());
    assert_eq!(
        talk.written.last().expect("a set")["params"]["sessionId"],
        "c1"
    );
    assert_eq!(
        talk.reported().permission,
        permission(Some("accept-edits"), "ACCEPT-EDITS")
    );

    // Without a choice no permission is sent.
    let mut talk = start(&Antigravity, resumed(None));
    talk.options(&[model("m2"), effort("high"), mode("default")]);
    assert_eq!(talk.set(), []);
    assert_eq!(
        talk.reported().permission,
        permission(Some("default"), "DEFAULT")
    );
}

#[test]
fn asking_leaves_an_agent_of_the_users_own() {
    let ask = || choosing(None, None, Some("ask"));
    let mut talk = start(&OpenCode, ask());
    talk.options(&[mode("yolo")]);
    assert_eq!(talk.set(), [("mode", "build")]);
    assert!(!talk.opened());
    talk.options(&[mode("build")]);
    assert_eq!(talk.reported().permission, permission(Some("ask"), "BUILD"));

    let mut talk = start(&OpenCode, ask());
    talk.options(&[mode("yolo")]);
    talk.refuse();
    assert!(talk.failed());
    let mut talk = start(&OpenCode, ask());
    talk.options(&[]);
    assert!(talk.failed());

    let mut talk = start(&OpenCode, ask());
    talk.options(&[mode("plan")]);
    assert_eq!(talk.set(), []);
    assert_eq!(talk.reported().permission, permission(Some("ask"), "PLAN"));

    let mut talk = start(&OpenCode, choosing(None, None, None));
    talk.options(&[mode("yolo")]);
    assert_eq!(talk.set(), []);
    assert_eq!(talk.reported().permission, permission(None, "YOLO"));
}

#[test]
fn a_command_that_skips_every_question_is_not_called_asking() {
    let replay = replay_with(&ANTIGRAVITY, "08-approval-skip-flag", |open| {
        open.settings.permission = Some(SKIP.into());
    });
    let reported = replay.events[&4].iter().find_map(|event| match event {
        Event::Reported(reported) => reported.permission.clone(),
        _ => None,
    });
    assert_eq!(reported, permission(None, "묻지 않고 실행"));
    let mut methods = replay
        .writes
        .iter()
        .filter_map(|line| line["method"].as_str());
    assert!(!methods.any(|method| method == "session/set_config_option"));
}

#[test]
fn hooks_of_the_folder_leave_no_value() {
    let open = Open {
        trust: FolderSettings::Use,
        shown: vec!["/w/.agents/hooks.json".into()],
        ..Open::default()
    };
    let mut talk = start(&Antigravity, open);
    talk.options(&[mode("default")]);
    assert_eq!(talk.reported().permission, permission(None, "DEFAULT"));
}

#[test]
fn an_option_that_cannot_be_read_is_left_out() {
    let odd_values = json!({
        "id": "model",
        "category": "model",
        "currentValue": "m1",
        "options": [
            {"name": "no value"},
            {"value": ""},
            {"value": 5},
            {"value": "m\u{1b}[8m"},
            {"value": "m1", "name": "One\u{1b}[8m"},
            7,
        ],
    });
    let many: Vec<String> = (0..33).map(|n| format!("e{n}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let efforts = option("thought_level", "thought_level", "e0", &many);
    let mut talk = start(&OpenCode, Open::default());
    talk.options(&[odd_values, efforts]);
    let models = talk.models().expect("models");
    assert_eq!(models.len(), 1);
    assert_eq!(
        (models[0].value.as_str(), models[0].label.as_str()),
        ("m1", "One")
    );
    assert_eq!(models[0].efforts, many[..32]);

    // An option whose current value cannot be sent back, or that lacks a part, is not there.
    for odd in [
        option("model", "model", "m\u{1b}", &["m1"]),
        option("model", "model", "", &["m1"]),
        json!({"id": 5, "category": "model", "currentValue": "m1", "options": []}),
        json!({"id": "model", "category": "model", "currentValue": 1, "options": []}),
        json!({"id": "model", "category": "model", "currentValue": "m1"}),
        json!({"id": "model", "category": "model", "currentValue": "m1", "options": {}}),
    ] {
        let mut talk = start(&OpenCode, Open::default());
        talk.options(&[odd.clone(), effort("low")]);
        assert_eq!(talk.models(), None, "{odd}");
        assert_eq!(talk.reported().model, None, "{odd}");
        assert_eq!(talk.reported().effort.as_deref(), Some("low"));
    }
}

#[test]
fn the_models_are_told_again_only_when_they_change() {
    let mut talk = start(&OpenCode, choosing(None, None, Some("ask")));
    talk.options(&[model("m1"), mode("yolo")]);
    talk.options(&[model("m1"), mode("build")]);
    let told = talk.events.iter().filter(|e| matches!(e, Event::Models(_)));
    assert_eq!(told.count(), 1);
}

fn notices(talk: &Talk) -> Vec<&str> {
    let texts = talk.events.iter().filter_map(|event| match event {
        Event::Item(update) => match &update.body {
            ChatItemBody::Notice { text, .. } => Some(text.as_str()),
            _ => None,
        },
        _ => None,
    });
    texts.collect()
}

/// An `Open` of the conversation `c1` that last had these.
fn reopening(model: Option<&str>, effort: Option<&str>) -> Open {
    let mut open = choosing(None, None, None);
    open.conversation = Some(Conversation {
        id: "c1".into(),
        used: true,
    });
    open.reported.model = model.map(str::to_owned);
    open.reported.effort = effort.map(str::to_owned);
    open
}

#[test]
fn a_later_set_that_undoes_an_earlier_one_stops_the_opening() {
    let mut talk = start(&OpenCode, choosing(Some("m2"), None, Some("ask")));
    talk.options(&[model("m1"), mode("yolo")]);
    talk.options(&[model("m2"), mode("yolo")]);
    talk.options(&[model("m1"), mode("build")]);
    assert_eq!(talk.set(), [("model", "m2"), ("mode", "build")]);
    assert!(talk.failed(), "{:?}", talk.events);
    // Also a value that was there from the start and needed no set.
    let mut talk = start(&OpenCode, choosing(Some("m1"), Some("high"), None));
    talk.options(&[model("m1"), effort("low")]);
    talk.options(&[model("m2"), effort("high")]);
    assert!(talk.failed(), "{:?}", talk.events);
}

#[test]
fn an_effort_that_a_later_set_takes_back_is_told() {
    let mut talk = start(&OpenCode, choosing(None, Some("high"), Some("ask")));
    talk.options(&[effort("low"), mode("yolo")]);
    talk.options(&[effort("high"), mode("yolo")]);
    talk.options(&[effort("low"), mode("build")]);
    assert!(talk.opened());
    assert_eq!(talk.reported().effort.as_deref(), Some("low"));
    let told = "이 모델은 추론 수준 high을(를) 제공하지 않아 low(으)로 이어 갑니다.";
    assert_eq!(notices(&talk), [told]);
}

#[test]
fn a_model_without_efforts_is_reported_with_none() {
    // The set of the model takes the option away.
    let mut open = reopening(None, Some("high"));
    open.settings.model = Some("m2".into());
    let mut talk = start(&OpenCode, open);
    talk.options(&[model("m1"), effort("high")]);
    talk.options(&[model("m2")]);
    assert_eq!(talk.reported().effort.as_deref(), Some(""));
    let told = "이 모델은 추론 수준을 고를 수 없어 high 없이 이어 갑니다.";
    assert_eq!(notices(&talk), [told]);

    // The empty value that was reported is no choice on the next opening.
    for (options, now) in [
        (vec![model("m1")], ""),
        (vec![model("m1"), effort("low")], "low"),
    ] {
        let mut open = reopening(Some("m1"), Some(""));
        open.settings.effort = Some(String::new());
        let mut talk = start(&OpenCode, open);
        talk.options(&options);
        assert_eq!(talk.set(), []);
        assert_eq!(talk.reported().effort.as_deref(), Some(now));
        assert_eq!(notices(&talk), [] as [&str; 0]);
    }

    // A tool that lists no options at all has not said.
    let mut talk = start(&OpenCode, choosing(None, None, None));
    talk.reply(json!({"sessionId": "n1"}));
    assert_eq!(talk.reported().effort, None);
}

#[test]
fn a_set_reply_without_options_keeps_what_is_known() {
    let mut talk = start(&OpenCode, choosing(None, Some("high"), None));
    talk.options(&[model("m1"), effort("low"), mode("build")]);
    talk.reply(json!({}));
    assert!(talk.opened());
    let kept = ReportedSettings {
        model: Some("m1".into()),
        effort: Some("low".into()),
        permission: permission(None, "BUILD"),
    };
    assert_eq!(talk.reported(), &kept);
    let told = "이 모델은 추론 수준 high을(를) 제공하지 않아 low(으)로 이어 갑니다.";
    assert_eq!(notices(&talk), [told]);

    let mut talk = start(&OpenCode, choosing(Some("m2"), None, None));
    talk.options(&[model("m1")]);
    talk.reply(json!({}));
    assert!(talk.failed());
}
