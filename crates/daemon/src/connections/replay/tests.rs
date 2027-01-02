use super::*;

#[test]
fn local_tool_summaries_are_pairable_and_never_become_real_invocations() {
    let events = convert(vec![
        ReplayItem::User("question".into()),
        ReplayItem::Tool(ItemStatus::Done),
        ReplayItem::Command(ItemStatus::Failed),
        ReplayItem::Answer("answer".into()),
    ])
    .expect("safe replay");
    assert_eq!(events.len(), 6);
    assert_eq!(events[0].kind, ExternalEventKind::User);
    assert_eq!(events[1].kind, ExternalEventKind::Tool);
    assert_eq!(events[2].kind, ExternalEventKind::ToolResult);
    assert_eq!(events[1].id, events[2].id);
    assert_ne!(events[1].id, events[3].id);
    assert_eq!(events[3].id, events[4].id);
    assert_eq!(events[3].text, "{}");
    assert_eq!(events[4].text, "실패");
    assert_eq!(events[5].kind, ExternalEventKind::Answer);
}

#[test]
fn omits_private_locations_and_media_without_clipping_the_result() {
    let events = convert(vec![
        ReplayItem::User("public\n/home/person/work/private\n![capture](image.png)".into()),
        ReplayItem::Answer(
            "summary\nC:\\Users\\name\\work\nfile:///tmp/owned\ndata:image/png;base64,AAAA".into(),
        ),
    ])
    .expect("masked");
    assert!(events[0].text.contains("public") && events[1].text.contains("summary"));
    let text = serde_json::to_string(&events).expect("event data");
    for secret in ["person", "private", "image.png", "Users", "owned", "AAAA"] {
        assert!(!text.contains(secret));
    }
    assert_eq!(
        convert(
            (0..129)
                .map(|_| ReplayItem::Tool(ItemStatus::Done))
                .collect()
        ),
        Err(ExternalFault::TooLarge)
    );
}

#[test]
fn plain_english_and_structured_results_survive_path_filtering() {
    let prose = "Run tests / review the changes. See https://example.invalid/review.\nThe literal \\n is a newline.";
    let panel = r#"{"version":"1.0","createSurface":{"catalogId":"https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json","surfaceId":"s","components":[{"id":"root","component":"Text","text":{"@path": "/title"}}],"dataModel":{"title":"Hello\nworld"}}}"#;
    assert_eq!(visible(prose.into()), prose);
    assert_eq!(visible(panel.into()), panel);
    for line in [
        r#"{"text":"/home/person/project"}"#,
        "workspace:/private/file",
        "D:/work/private",
    ] {
        assert!(!visible(line.into()).contains('/'));
    }
}

#[test]
fn markdown_and_unicode_delimiters_cannot_hide_local_locations() {
    for text in [
        "**/home/person/private**",
        "_/work/private_",
        "발견 ‘/tmp/private’",
        "«/tmp/private»",
        "폴더「/mnt/c/private」",
        "경로：/root/private",
        "폴더→/work/private",
        "—/tmp/private",
        "•/tmp/private",
        "파일\u{200b}/etc/private",
        "🗂/var/private",
        "_.\\private_",
    ] {
        assert!(!visible(text.into()).contains("private"), "{text}");
    }
}
