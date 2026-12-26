use super::test_fixture::*;
use super::*;
use crate::{
    AgentUsage, AgentsError, ListAgents, SetAgentTitle, TitleExpect,
    chat::test_fixture::{Fixture, answer, item},
    service::now_ms,
    state::AgentState,
};
use devbox_harness::model::ChatItemBody;
use devbox_protocol::Fail;
use serde_json::json;
use std::time::{Duration, Instant};

async fn find(f: &Fixture, text: &str) -> HistoryPage {
    f.svc.history(words(text)).await.expect("history")
}

async fn today(f: &Fixture) -> usize {
    let list = ListAgents {
        include_closed_hours: Some(24),
        after_id: None,
    };
    f.svc.list(list).await.expect("list").items.len()
}

async fn rename(f: &Fixture, id: &str, from: &str, to: &str) {
    let rename = SetAgentTitle {
        id: id.into(),
        title: to.into(),
        expect: TitleExpect { title: from.into() },
    };
    f.svc.set_title(rename).await.expect("rename");
}

fn other(body: serde_json::Value) -> crate::chat::model::StoredItem {
    item(serde_json::from_value::<ChatItemBody>(body).expect("item"))
}

#[tokio::test]
async fn yesterdays_task_is_found_by_a_word_of_its_answer() {
    let f = Fixture::new();
    let yesterday = now_ms() - 25 * 3_600_000;
    let items = vec![
        user("찾아 줘"),
        answer("먼저 봅니다."),
        other(json!({"kind":"command","command":"ls"})),
        answer("숲에 숨은참새둥지가 있습니다."),
    ];
    let task = closed("a", "숲", yesterday);
    put(&f.svc.db, task, Some(items)).await;
    let other = closed("b", "들", yesterday);
    put(&f.svc.db, other, Some(vec![answer("여기는 없습니다.")])).await;
    let index = IndexDb::open(&f.svc.paths.index_db_path).expect("index");
    f.svc.start_history(index).expect("start");
    filled(f.svc.history.get().expect("index")).await;

    assert_eq!(today(&f).await, 0);
    let page = find(&f, "참새").await;
    assert_eq!(ids(&page), ["a"]);
    assert_eq!((page.next, page.filling), (None, false));
    let entry = &page.items[0];
    assert_eq!((entry.title.as_str(), entry.closed_ms), ("숲", yesterday));
    let found = entry.found.as_ref().expect("found");
    assert_eq!(found.part, HistoryPart::Answer);
    assert_eq!(found.position, Some(4));
    assert_eq!(found.text, "숲에 숨은참새둥지가 있습니다.");
    assert_eq!(marked(found), ["참새"]);
}

#[tokio::test]
async fn an_excerpt_starts_near_the_match() {
    const LONGEST: usize = 1024 * 1024;
    let mut text = "😀".repeat(LONGEST / 8);
    text.push_str(" 바늘 뒤 check_auth ");
    text.extend(std::iter::repeat_n('x', LONGEST - text.len()));
    let mut body = ChatItemBody::Answer {
        text: text.clone(),
        questions: vec![],
    };
    body.bound();
    let whole = ChatItemBody::Answer {
        text: text.clone(),
        questions: vec![],
    };
    assert_eq!(body, whole, "an item holds this much");
    let mut past = Past::new();
    put(&past.db, closed("a", "더미", 1), Some(vec![item(body)])).await;
    past.start();
    past.filled().await;
    let found = past.only("바늘").await.found.expect("found");
    assert_eq!(found.text.chars().count(), 160);
    assert_eq!(marked(&found), ["바늘"]);
    // 39 faces of two units and the space.
    assert_eq!(found.ranges[0], (79, 81));
    let found = past.only("auth").await.found.expect("auth");
    assert_eq!(marked(&found), ["auth"]);
}

#[tokio::test]
async fn output_and_secrets_are_not_found() {
    let token = "sk-Zyxwvutsrqponmlkjihg9876";
    let mut past = Past::new();
    let items = vec![
        user("zebrastripes 부탁"),
        other(json!({"kind":"thinking","text":"thinkingword"})),
        other(
            json!({"kind":"command","command":"commandword","output":{"text":"outputword","leftOut":0}}),
        ),
        other(json!({"kind":"files","files":[{"path":"/home/me/pathword","diff":"+diffword"}]})),
        other(
            json!({"kind":"tool","name":"toolword","input":"inputword","output":{"text":"resultword","leftOut":0}}),
        ),
        other(json!({"kind":"plan","text":"planword"})),
        other(json!({"kind":"notice","text":"noticeword"})),
        other(json!({"kind":"request","id":"r","ask":{"type":"question","text":"askedword"}})),
        answer(&format!("열쇠는 {token} 입니다.")),
    ];
    let mut task = closed("a", &format!("제목 {token}"), 1);
    task.workdir = "/home/me/folderword".into();
    put(&past.db, task, Some(items)).await;
    past.start();
    past.filled().await;
    for word in [
        "thinkingword",
        "commandword",
        "outputword",
        "pathword",
        "diffword",
        "toolword",
        "inputword",
        "resultword",
        "planword",
        "noticeword",
        "askedword",
        "folderword",
        token,
        "Zyxwvutsrqponmlkjihg9876",
    ] {
        assert!(past.find(word).await.items.is_empty(), "{word}");
    }
    let entry = past.only("열쇠").await;
    assert_eq!(entry.title, "제목 [REDACTED]");
    let found = entry.found.expect("found");
    assert_eq!(found.text, "열쇠는 [REDACTED] 입니다.");

    let mut bytes = vec![];
    for name in ["index.db", "index.db-wal"] {
        bytes.extend(std::fs::read(past.file(name)).expect("owned index"));
    }
    bytes.make_ascii_lowercase();
    // The index leaves out how a term begins if the one before it begins the same.
    let holds = |word: &str| {
        let end = &word.as_bytes()[2..];
        bytes.windows(end.len()).any(|bytes| bytes == end)
    };
    assert!(holds("zebrastripes"), "the words are in these files");
    let hidden = ["zyxwvutsrqponmlkjihg9876", "folderword", "pathword"];
    let held: Vec<&str> = hidden.into_iter().filter(|word| holds(word)).collect();
    assert!(held.is_empty(), "{held:?}");
}

#[tokio::test]
async fn a_word_after_hangul_is_found() {
    let mut past = Past::new();
    let items = vec![answer("먼저 서버API 설정을 봅니다")];
    put(&past.db, closed("a", "제목", 1), Some(items)).await;
    past.start();
    past.filled().await;
    for word in ["API", "서버", "설정"] {
        let found = past.only(word).await.found.expect("found");
        assert_eq!(marked(&found), [word]);
    }
    let found = past.only("설정 api").await.found.expect("found");
    assert_eq!(marked(&found), ["API", "설정"]);
}

#[tokio::test]
async fn a_task_closed_just_now_is_found() {
    let f = service().await;
    f.chat("a", AgentState::Idle).await;
    let usage = AgentUsage::default();
    let close = f.svc.close_task("a", CloseHow::Ended, usage, |_, _| Ok(()));
    close.await.expect("close");
    rename(&f, "a", "제목", "갓 끝난 일").await;
    let page = find(&f, "끝난").await;
    assert_eq!((ids(&page), page.filling), (vec!["a"], false));

    let hold = f.svc.history.get().expect("index").hold.clone();
    hold.after(0);
    rename(&f, "a", "갓 끝난 일", "또 바꾼 일").await;
    let asked = Instant::now();
    let page = find(&f, "바꾼").await;
    assert!(asked.elapsed() >= Duration::from_secs(1));
    assert_eq!((ids(&page), page.filling), (vec![], true));
    hold.open();
    let page = find(&f, "바꾼").await;
    assert_eq!((ids(&page), page.filling), (vec!["a"], false));
}

#[tokio::test]
async fn a_change_goes_before_what_is_being_filled() {
    let mut past = Past::new();
    let many = (0..1200).map(|n| answer(&format!("답 {n}"))).collect();
    put(&past.db, closed("long", "긴 일", 2), Some(many)).await;
    put(&past.db, closed("last", "먼 일", 1), Some(vec![])).await;
    let hold = past.start();
    hold.after(1);
    hold.held().await;
    put(&past.db, closed("now", "지금 일", 3), Some(vec![])).await;
    past.told("now");
    // The held batch and the one of the changed task.
    hold.after(1);
    let page = past.find("지금").await;
    assert_eq!((ids(&page), page.filling), (vec!["now"], true));
    assert!(past.find("먼").await.items.is_empty());
    hold.open();
    past.filled().await;
    past.only("먼").await;
    assert_eq!(past.rows("long").await, (1201, 1201));
}

#[tokio::test]
async fn every_word_is_in_one_text() {
    let mut past = Past::new();
    let apart = vec![answer("서버를 켭니다"), answer("설정을 엽니다")];
    put(&past.db, closed("apart", "하나", 2), Some(apart)).await;
    let together = vec![answer("서버의 설정을 엽니다")];
    put(&past.db, closed("together", "둘", 1), Some(together)).await;
    past.start();
    past.filled().await;
    assert_eq!(ids(&past.find("서버 설정").await), ["together"]);
    assert_eq!(ids(&past.find("서버").await), ["apart", "together"]);
}

#[tokio::test]
async fn the_cursor_neither_repeats_nor_skips() {
    for text in ["", "같은"] {
        let mut past = Past::new();
        for n in 0..100 {
            let task = closed(&format!("t{n:03}"), "같은 말", 1000);
            put(&past.db, task, Some(vec![])).await;
        }
        past.start();
        past.filled().await;
        let mut seen: Vec<String> = vec![];
        let mut cursor = None;
        for page_number in 0.. {
            let page = past
                .read(GetHistory {
                    cursor,
                    limit: Some(7),
                    ..words(text)
                })
                .await;
            assert!(page.items.len() <= 7);
            seen.extend(page.items.into_iter().map(|item| item.id));
            if page_number == 3 {
                put(&past.db, closed("new", "같은 말", 2000), Some(vec![])).await;
                past.told("new");
            }
            cursor = page.next;
            if cursor.is_none() {
                break;
            }
        }
        let expected: Vec<String> = (0..100).rev().map(|n| format!("t{n:03}")).collect();
        assert_eq!(seen, expected, "{text:?}");
    }
}

#[tokio::test]
async fn a_page_with_a_missing_task_goes_on() {
    let mut past = Past::new();
    for (id, at) in [("a", 1), ("b", 2), ("c", 3)] {
        put(&past.db, closed(id, "같은 말", at), Some(vec![])).await;
    }
    past.start();
    past.filled().await;
    past.remove("b").await;
    let two = GetHistory {
        limit: Some(2),
        ..words("같은")
    };
    let page = past.read(two.clone()).await;
    assert_eq!(ids(&page), ["c"]);
    let page = past
        .read(GetHistory {
            cursor: page.next,
            ..two
        })
        .await;
    assert_eq!((ids(&page), &page.next), (vec!["a"], &None));
}

#[tokio::test]
async fn a_renamed_task_is_found_by_its_new_title() {
    let f = service().await;
    f.chat("a", AgentState::Idle).await;
    let usage = AgentUsage::default();
    let close = f.svc.close_task("a", CloseHow::Ended, usage, |_, _| Ok(()));
    close.await.expect("close");
    assert_eq!(ids(&find(&f, "제목").await), ["a"]);
    rename(&f, "a", "제목", "새 이름").await;
    let page = find(&f, "이름").await;
    assert_eq!(ids(&page), ["a"]);
    let found = page.items[0].found.as_ref().expect("found");
    assert_eq!(found.part, HistoryPart::Title);
    assert_eq!((found.text.as_str(), found.position), ("새 이름", None));
    assert!(find(&f, "제목").await.items.is_empty());
}

#[tokio::test]
async fn an_archived_task_is_found() {
    let f = service().await;
    let mut task = terminal("a", "치운 일", now_ms());
    task.closed_how = Some(CloseHow::Archived);
    put(&f.svc.db, task, None).await;
    let index = f.svc.history.get().expect("index");
    index.look_again(&["a".into()]).await.expect("look");
    assert_eq!(today(&f).await, 0);
    assert_eq!(ids(&find(&f, "치운").await), ["a"]);
    let list = find(&f, "").await;
    assert_eq!(ids(&list), ["a"]);
    assert_eq!(list.items[0].closed_how, Some(CloseHow::Archived));
    assert_eq!(list.items[0].found, None);
}

#[tokio::test]
async fn a_conversation_is_found_by_what_was_said_in_it() {
    let mut past = Past::new();
    let mut never = closed("never", "시작 못한 일", 1);
    never.prompt = "보내지 못한 부탁".into();
    put(&past.db, never, Some(vec![])).await;
    let mut held = closed("held", "나눈 일", 2);
    held.prompt = "처음 부탁".into();
    let said = vec![user("처음 부탁"), answer("대답")];
    put(&past.db, held, Some(said.clone())).await;
    // Moved to a terminal, where more was asked.
    let mut moved = terminal("moved", "옮긴 일", 3);
    moved.prompt = "처음 부탁".into();
    moved.follow_ups =
        serde_json::from_value(json!([{"atMs":1,"text":"터미널에서 부탁"}])).expect("follow-up");
    put(&past.db, moved, Some(said)).await;
    past.start();
    past.filled().await;

    let of = |entry: HistoryEntry| {
        let found = entry.found.expect("found");
        (entry.id, found.part, found.position)
    };
    let instruction = HistoryPart::Instruction;
    let only = past.only("보내지").await;
    assert_eq!(of(only), ("never".into(), instruction, None));
    let only = past.only("터미널에서").await;
    assert_eq!(of(only), ("moved".into(), instruction, None));
    let page = past.find("처음").await;
    let found: Vec<_> = page.items.into_iter().map(of).collect();
    assert_eq!(
        found,
        [
            ("moved".into(), instruction, Some(1)),
            ("held".into(), instruction, Some(1))
        ]
    );
    // The title, the instruction and the answer: the prompt is not there twice.
    assert_eq!(past.rows("held").await.0, 3);
    assert_eq!(past.rows("moved").await.0, 4);
}

#[tokio::test]
async fn filters_and_dates_meet() {
    let mut past = Past::new();
    for (id, profile, project, at) in [
        ("a", "codex", Some("p"), 100),
        ("b", "claude", None, 200),
        ("c", "codex", None, 300),
        ("d", "claude", Some("q"), 400),
    ] {
        let mut task = terminal(id, "같은 말", at);
        task.profile = profile.into();
        task.project_id = project.map(Into::into);
        put(&past.db, task, None).await;
    }
    past.start();
    past.filled().await;
    let codex = || Some("codex".to_owned());
    let unlinked = || Some(HistoryPlace::Unlinked);
    let project = |id: &str| {
        Some(HistoryPlace::Project {
            project_id: id.into(),
        })
    };
    for text in ["", "같은"] {
        let all = || words(text);
        for (p, expected) in [
            (all(), vec!["d", "c", "b", "a"]),
            (
                GetHistory {
                    profile: codex(),
                    ..all()
                },
                vec!["c", "a"],
            ),
            (
                GetHistory {
                    place: unlinked(),
                    ..all()
                },
                vec!["c", "b"],
            ),
            (
                GetHistory {
                    place: project("p"),
                    ..all()
                },
                vec!["a"],
            ),
            (
                GetHistory {
                    place: project("none"),
                    ..all()
                },
                vec![],
            ),
            (
                GetHistory {
                    from_ms: Some(200),
                    ..all()
                },
                vec!["d", "c", "b"],
            ),
            (
                GetHistory {
                    to_ms: Some(300),
                    ..all()
                },
                vec!["b", "a"],
            ),
            (
                GetHistory {
                    profile: codex(),
                    place: unlinked(),
                    from_ms: Some(300),
                    to_ms: Some(301),
                    ..all()
                },
                vec!["c"],
            ),
            (
                GetHistory {
                    place: project("p"),
                    from_ms: Some(101),
                    ..all()
                },
                vec![],
            ),
        ] {
            let shown = format!("{p:?}");
            assert_eq!(ids(&past.read(p).await), expected, "{shown}");
        }
    }
}

#[tokio::test]
async fn without_an_index_past_tasks_are_still_listed() {
    let f = Fixture::new();
    put(&f.svc.db, terminal("a", "끝난 일", 1), None).await;
    let list = find(&f, " ").await;
    assert_eq!((ids(&list), list.filling), (vec!["a"], false));
    let failed = f.svc.history(words("끝난")).await;
    assert!(matches!(failed, Err(Fail::Internal(_))), "{failed:?}");
}

#[tokio::test]
async fn a_request_out_of_bounds_is_refused() {
    let mut past = Past::new();
    put(&past.db, terminal("a", "끝난 일!!", 1), None).await;
    past.start();
    past.filled().await;
    let limit = |limit| GetHistory {
        limit: Some(limit),
        ..words("")
    };
    let cursor = |cursor: &str| GetHistory {
        cursor: Some(cursor.into()),
        ..words("")
    };
    let long = "가".repeat(201);
    let refused = [words(&long), words("a\0b"), limit(0), limit(51)];
    let cursors = ["", "1", "1.", ".a", "a.b", "1.a/b"].map(cursor);
    for p in refused.into_iter().chain(cursors) {
        let shown = format!("{p:?}");
        let answer = query::read(&past.db, Some(past.index()), p).await;
        assert!(
            matches!(answer, Err(Fail::Domain(AgentsError::InvalidInput))),
            "{shown}"
        );
    }
    past.find(&"가".repeat(200)).await;
    // Nothing that can be searched is nothing found.
    assert!(past.find("!!").await.items.is_empty());
}
