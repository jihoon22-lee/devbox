//! What a tool tells about itself, the types the app reads it with, and that a request's card
//! shows every text written out.

use super::check_contract;
use crate::adapter::*;
use crate::model::*;
use ts_rs::TS;

/// Adding a family makes this stop compiling.
fn families() -> impl Iterator<Item = Family> {
    std::iter::successors(Some(Family::Codex), |family| match family {
        Family::Codex => Some(Family::Claude),
        Family::Claude => Some(Family::Synthetic),
        Family::Synthetic => Some(Family::Antigravity),
        Family::Antigravity => Some(Family::OpenCode),
        Family::OpenCode => Some(Family::Pi),
        Family::Pi => Some(Family::Omp),
        Family::Omp => Some(Family::Registered),
        Family::Registered => None,
    })
}

/// Every item in order. Adding one makes this stop compiling.
fn items() -> impl Iterator<Item = SupportItem> {
    use SupportItem::*;
    std::iter::successors(Some(Approval), |item| match item {
        Approval => Some(Question),
        Question => Some(Interrupt),
        Interrupt => Some(Steer),
        Steer => Some(Resume),
        Resume => Some(History),
        History => Some(Commands),
        Commands => Some(Context),
        Context => Some(Compact),
        Compact => Some(Work),
        Work => Some(Delegation),
        Delegation => None,
    })
}

#[test]
fn every_tool_tells_each_item_once() {
    for family in families() {
        let tool = tool(family);
        let support = tool.support();
        let told = support.iter().map(|(item, _)| *item);
        assert!(told.eq(items()), "{family:?} {support:?}");
        let features = tool.features();
        for (item, feature) in [
            (SupportItem::Steer, features.steer),
            (SupportItem::Compact, features.compact),
            (SupportItem::Work, features.work),
        ] {
            let seen = support.contains(&(item, Support::Yes));
            assert_eq!(feature, seen, "{family:?} {item:?}");
        }
    }

    let unknown = |family| {
        let support = tool(family).support().iter();
        let other = support.filter(|(_, support)| *support != Support::Yes);
        other.copied().collect::<Vec<_>>()
    };
    let delegation = [(SupportItem::Delegation, Support::Unknown)];
    assert!(unknown(Family::Codex).is_empty());
    assert!(unknown(Family::Claude).is_empty());
    assert!(
        tool(Family::OpenCode)
            .support()
            .contains(&(SupportItem::Delegation, Support::Yes))
    );
    assert!(
        tool(Family::Antigravity)
            .support()
            .contains(&(SupportItem::Delegation, Support::Yes))
    );
    assert_eq!(
        unknown(Family::Pi),
        [
            (SupportItem::Approval, Support::No),
            (SupportItem::History, Support::No),
            (SupportItem::Work, Support::No)
        ]
    );
    assert_eq!(unknown(Family::Omp), [(SupportItem::History, Support::No)]);
    assert_eq!(unknown(Family::Synthetic), delegation);
    assert_eq!(tool(Family::Codex).resume_proven(), Some("0.180.0"));
    assert_eq!(tool(Family::Claude).resume_proven(), Some("2.1.358"));
}

#[test]
fn helpers_are_named_as_the_kernel_names_them() {
    for family in families() {
        let helpers = tool(family).helpers();
        let names: Vec<&str> = helpers.iter().map(|h| h.name).collect();
        let comm = |name: &str| (1..=15).contains(&name.len()) && !name.contains('/');
        for (at, helper) in helpers.iter().enumerate() {
            let name = helper.name;
            assert!(comm(name), "{family:?} {name}");
            assert!(!names[..at].contains(&name), "{family:?} {name}");
            if let Some(work) = helper.work {
                assert!(comm(work), "{family:?} {work}");
                assert!(helper.children, "{family:?} {name}");
                assert!(!names.contains(&work), "{family:?} {work}");
            }
        }
    }
}

#[test]
fn a_tool_started_apart_is_told_the_folder() {
    use FolderSettings::{NotAsked, Use, Without};
    for family in families() {
        let tool = tool(family);
        for trust in [Use, Without, NotAsked] {
            if !tool.start_apart(trust) {
                continue;
            }
            let open = Open {
                folder: "/w/a b".into(),
                trust,
                ..Open::default()
            };
            let arguments = tool.arguments(&open);
            let named = arguments.iter().any(|word| word.contains("/w/a b"));
            assert!(named, "{family:?} {trust:?} {arguments:?}");
        }
    }
}

#[test]
fn codex_needs_nothing_more() {
    let codex = tool(Family::Codex);
    let dir = tempfile::TempDir::new().expect("folder");
    let place = Place {
        folder: dir.path(),
        home: dir.path(),
        var: &|_| None,
        command: "codex",
    };
    let before = Open {
        unsettled: vec!["i".into()],
        ..Open::default()
    };
    let mut open = before.clone();
    codex.recall(&mut open, &place).expect("recall");
    assert_eq!(open, before);
    assert_eq!(codex.environment(&place, &open).expect("look"), []);
    assert_eq!(codex.helpers(), []);
    use FolderSettings::{NotAsked, Use, Without};
    assert!(
        ![Use, Without, NotAsked]
            .map(|trust| codex.start_apart(trust))
            .contains(&true)
    );
}

/// Of a tool the user registered only an open one tells that it takes images.
#[test]
fn every_tool_has_a_form_for_the_images_it_takes() {
    use ImageForm::{Bytes, No, Path};
    for (family, form) in [
        (Family::Codex, Path),
        (Family::Claude, Bytes),
        (Family::OpenCode, Bytes),
        (Family::Antigravity, Bytes),
        (Family::Pi, Bytes),
        (Family::Omp, Bytes),
        (Family::Registered, Bytes),
        (Family::Synthetic, No),
    ] {
        let tool = tool(family);
        assert_eq!(tool.images(), form, "{family:?}");
        let known = form != No && family != Family::Registered;
        assert_eq!(tool.features().images, known, "{family:?}");
    }
}

#[test]
fn the_app_can_read_what_a_tool_tells() {
    let config = ts_rs::Config::new().with_large_int("number");
    let declared = [
        ChatFeatures::decl(&config),
        FolderSettings::decl(&config),
        ChatContent::decl(&config),
        TurnBy::decl(&config),
        OpenFailure::decl(&config),
        TokenCount::decl(&config),
        ChatCommand::decl(&config),
        ChatWork::decl(&config),
        SupportItem::decl(&config),
        Support::decl(&config),
    ]
    .join("\n");
    for part in [
        "slashText: boolean",
        "\"notAsked\"",
        "\"type\": \"command\", name: string, args: string",
        "\"type\": \"folderFiles\", files: Array<string>",
        "cacheRead: number",
        "turn?: string",
        "process: boolean",
        "\"delegation\"",
        "\"unknown\"",
    ] {
        assert!(declared.contains(part), "{part} in {declared}");
    }
}

/// What the contract says of a request with `ask`.
fn asked(ask: ChatAsk) -> Result<(), &'static str> {
    let request = ChatRequest {
        id: "r".into(),
        state: RequestState::Open,
        ask,
        ..ChatRequest::default()
    };
    let opened = Event::Opened {
        conversation: "c".into(),
        version: None,
        replaced: false,
    };
    let item = Event::Item(ItemUpdate {
        key: "r".into(),
        turn: None,
        open: true,
        body: ChatItemBody::Request(Box::new(request)),
    });
    let line = Input::Line {
        stream: Stream::Out,
        bytes: b"",
    };
    let step = Step {
        events: vec![opened, item],
        ..Step::default()
    };
    let trace = [(Input::Started, Step::default()), (line, step)];
    check_contract(&trace).map_err(|broken| broken.rule)
}

#[test]
fn every_text_of_a_card_is_written_out() {
    let permission = |texts: [&str; 6]| ChatAsk::Permission {
        action: PermissionAction::Files,
        subject: texts[0].into(),
        folder: Some(texts[1].into()),
        files: vec![ChatFile {
            path: texts[2].into(),
            change: ChatFileChange::Move {
                to: texts[3].into(),
            },
            diff: texts[4].into(),
            left_out: 0,
        }],
        reason: Some(texts[5].into()),
    };
    let question = |texts: [&str; 4]| ChatAsk::Question {
        asker: None,
        text: texts[0].into(),
        fields: vec![ChatField {
            label: texts[1].into(),
            options: vec![FieldOption {
                // Goes back to the tool as it is.
                value: "\u{7}".into(),
                label: texts[2].into(),
                description: Some(texts[3].into()),
            }],
            ..ChatField::default()
        }],
    };
    let caught = Err("what a tool did is written out");
    assert_eq!(asked(permission(["a"; 6])), Ok(()));
    for at in 0..6 {
        let mut texts = ["a"; 6];
        texts[at] = "\u{7}";
        assert_eq!(asked(permission(texts)), caught, "permission {at}");
    }
    assert_eq!(asked(question(["a"; 4])), Ok(()));
    for at in 0..4 {
        let mut texts = ["a"; 4];
        texts[at] = "\u{7}";
        assert_eq!(asked(question(texts)), caught, "question {at}");
    }
    let asker = ChatAsk::Question {
        asker: Some("\u{7}".into()),
        text: "a".into(),
        fields: Vec::new(),
    };
    assert_eq!(asked(asker), caught);
}
