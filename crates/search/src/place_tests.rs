use crate::fixture::*;
use crate::*;

#[tokio::test]
async fn hits_without_a_place_look_as_before() -> T {
    let s = fixture();
    s.index_note("label.md", "label", "body").await?;
    let notes = s.notes("label", 5).await?;
    let title = serde_json::to_value(&notes.items[0])?;
    assert!(title.get("titleRangesUtf16").is_some());
    assert!(title.get("found").is_none() && title.get("columnUtf16").is_none());
    let chunks = s.run(q("label", &[Scope::Files])).await.expect("files");
    let file = serde_json::to_value(chunks.iter().flat_map(|c| &c.items).next().expect("file"))?;
    assert!(file.get("found").is_none() && file.get("columnUtf16").is_none());
    assert!(file.get("titleRangesUtf16").is_none());
    Ok(())
}

#[tokio::test]
async fn a_note_hit_names_the_place_of_its_first_mark() -> T {
    let corpus = [
        "데몬재시작",
        "프로젝트설정",
        "한글검색기",
        "터미널입력",
        "설정파일",
        "자동저장",
        "알림서비스",
        "코드리뷰",
        "승인절차",
        "활동기록",
        "브리지연결",
        "에이전트작업",
    ];
    let mut queries = std::collections::BTreeSet::new();
    for body in corpus {
        let chars: Vec<_> = body.chars().collect();
        for len in 1..=chars.len() {
            queries.extend(
                chars
                    .windows(len)
                    .map(|part| part.iter().collect::<String>()),
            );
        }
    }
    assert_eq!(queries.len(), 159);
    let s = fixture();
    for prefix in [
        "",
        "\u{feff}first\r\nsecond\r\n",
        "---\ntitle: example\n---\n",
        "🚀e\u{301} ",
    ] {
        for (i, body) in corpus.iter().enumerate() {
            s.index_note(&format!("{i}.md"), "fixture", &format!("{prefix}{body}"))
                .await?;
        }
        let mut count = 0;
        for query in &queries {
            let expected: Vec<_> = corpus
                .iter()
                .enumerate()
                .filter(|(_, body)| body.contains(query))
                .map(|(i, _)| i)
                .collect();
            let mut actual = vec![];
            for hit in s.notes(query, 20).await?.items {
                let i = hit
                    .path
                    .strip_suffix(".md")
                    .expect("fixture")
                    .parse::<usize>()?;
                actual.push(i);
                let source = format!("{prefix}{}", corpus[i]);
                let editor = source
                    .strip_prefix('\u{feff}')
                    .unwrap_or(&source)
                    .replace("\r\n", "\n");
                let place = hit.found.expect("first match");
                let end = place.at_utf16 + place.text.encode_utf16().count() as u32;
                assert!(hl(&editor, (place.at_utf16, end)) == place.text);
                assert!(place.text == *query);
                assert!(hl(&hit.snippet, hit.ranges_utf16[0]) == place.text);
            }
            actual.sort_unstable();
            assert_eq!(actual, expected);
            count += actual.len();
        }
        assert_eq!(count, 167);
    }
    Ok(())
}

#[tokio::test]
async fn a_mixed_word_is_one_place() -> T {
    let s = fixture();
    for word in [
        "서버API",
        "배포CI",
        "빌드ID",
        "장애500",
        "결제RPC",
        "런타임SDK",
        "버전v2",
        "작업123",
        "연결HTTP",
        "환경WSL",
        "로컬DB",
        "로그인OAuth",
    ] {
        s.index_note("one.md", "memo", word).await?;
        s.index_note("two.md", word, "memo").await?;
        let hits = s.notes(word, 10).await?;
        let [title, body] = hits.items.as_slice() else {
            panic!("expected two hits")
        };
        assert!(
            body.found
                .as_ref()
                .is_some_and(|p| p.at_utf16 == 0 && p.text == word)
        );
        assert!(title.found.is_none() && title.ranges_utf16.is_empty());
        let marked: String = title
            .title_ranges_utf16
            .iter()
            .map(|&r| hl(&title.title, r))
            .collect();
        assert!(marked == word);
    }
    Ok(())
}

#[tokio::test]
async fn title_marks_count_utf16_and_stop_at_the_cut() -> T {
    let s = fixture();
    s.index_note("a.md", "🚀 서버 점검", "body").await?;
    let result = s.notes("서버 점검", 5).await?;
    assert_eq!(result.items[0].title_ranges_utf16, [(3, 5), (6, 8)]);
    for n in [254, 256] {
        s.index_note("a.md", &format!("{}서버점검", " ".repeat(n)), "body")
            .await?;
        let hits = s.notes("서버점검", 5).await?;
        assert_eq!(hits.items.len(), 1);
        assert!(hits.items[0].title_ranges_utf16.is_empty());
        let mut query = q("서버점검", &[Scope::Notes]);
        query.case_sensitive = true;
        let rows = stream(&s, query).await;
        assert_eq!(rows.len(), 1);
        assert!(rows[0].title_ranges_utf16.is_empty());
    }
    Ok(())
}

async fn stream(s: &Sx, query: SearchQuery) -> Vec<SearchHit> {
    s.run(query)
        .await
        .expect("stream")
        .into_iter()
        .flat_map(|c| c.items)
        .collect()
}

#[tokio::test]
async fn a_scan_names_the_same_place() -> T {
    let s = fixture();
    s.index_note("scan.md", "서버API2", "🚀\r\n서버api1 서버API2 서버API3")
        .await?;
    for (text, regex) in [("서버API2", false), ("서버API[0-9]", true)] {
        let mut query = q(text, &[Scope::Notes]);
        query.regex = regex;
        query.case_sensitive = true;
        let rows = stream(&s, query).await;
        let place = rows[0].found.as_ref().expect("match");
        assert_eq!(place.at_utf16, 10);
        assert!(place.text == "서버API2");
        assert_eq!(rows[0].title_ranges_utf16, [(0, 6)]);
        assert!(hl(&rows[0].snippet, rows[0].ranges_utf16[0]) == place.text);
    }
    Ok(())
}

#[tokio::test]
async fn a_long_match_keeps_a_short_text() -> T {
    let s = fixture();
    s.index_note("long.md", "memo", &"🚀".repeat(1000)).await?;
    let mut query = q("🚀+", &[Scope::Notes]);
    query.regex = true;
    let rows = stream(&s, query).await;
    assert_eq!(
        rows[0].found.as_ref().expect("match").text.chars().count(),
        256
    );
    Ok(())
}

#[tokio::test]
async fn a_code_hit_names_its_column() {
    let s = fixture();
    let root = s.project("p");
    write(
        &root.join("code.rs"),
        format!(
            "\u{feff}needle\r\n한글🚀 needle\r\n{}needle\r\n",
            "a".repeat(600)
        ),
    );
    let rows = stream(&s, q("needle", &[Scope::Code])).await;
    let places: Vec<_> = rows.iter().map(|r| (r.line, r.column_utf16)).collect();
    assert_eq!(
        places,
        [(Some(1), Some(0)), (Some(2), Some(5)), (Some(3), Some(600))]
    );
    let mut end = q("$", &[Scope::Code]);
    end.regex = true;
    let rows = stream(&s, end).await;
    assert!(!rows.is_empty() && rows.iter().all(|r| r.column_utf16.is_none()));
}

#[tokio::test]
async fn regex_places_follow_editor_line_endings() -> T {
    let s = fixture();
    for (body, pattern, expected) in [
        ("🚀 TODO fix\r\nnext", "TODO.*", Some("TODO fix")),
        ("🚀 \r\nnext", r"\r", None),
        ("🚀 \rnext", r"\r", Some("\r")),
    ] {
        s.index_note("scan.md", "memo", body).await?;
        let mut query = q(pattern, &[Scope::Notes]);
        query.regex = true;
        let rows = stream(&s, query).await;
        let found = rows[0].found.as_ref();
        assert_eq!(found.map(|p| p.text.as_str()), expected);
        if let Some(place) = found {
            let editor = body.replace("\r\n", "\n");
            let end = place.at_utf16 + place.text.encode_utf16().count() as u32;
            assert_eq!(hl(&editor, (place.at_utf16, end)), place.text);
        }
    }
    Ok(())
}

#[tokio::test]
async fn regex_title_marks_use_the_full_title() -> T {
    let s = fixture();
    let title = format!("{}endmore", " ".repeat(253));
    s.index_note("scan.md", &title, "end").await?;
    for pattern in ["end$", "end.*", "end"] {
        let mut query = q(pattern, &[Scope::Notes]);
        query.regex = true;
        let rows = stream(&s, query).await;
        let marks = &rows[0].title_ranges_utf16;
        if pattern == "end" {
            assert_eq!(marks, &[(253, 256)]);
        } else {
            assert!(marks.is_empty());
        }
    }
    Ok(())
}

#[tokio::test]
async fn unicode61_places_use_the_original_spelling_in_body_and_title() -> T {
    let s = fixture();
    let before = format!("{}\r\n🚀 서버", "long ".repeat(80));
    for (query, spelling) in [
        ("config.toml", "config-toml"),
        ("config.toml", "config toml"),
        ("api_v1", "api/v1"),
        ("cafe", "café"),
        ("café", "cafe\u{301}"),
    ] {
        s.index_note("body.md", "memo", &format!("{before}{spelling}"))
            .await?;
        s.index_note("title.md", &format!("🚀 서버{spelling}"), "unrelated")
            .await?;
        let hits = s.notes(query, 5).await?;
        assert_eq!(hits.items.len(), 2);
        let body = hits
            .items
            .iter()
            .find(|h| h.path == "body.md")
            .expect("body");
        let title = hits
            .items
            .iter()
            .find(|h| h.path == "title.md")
            .expect("title");
        let place = body.found.as_ref().expect("body place");
        assert_eq!(
            place.at_utf16 as usize,
            before.replace("\r\n", "\n").encode_utf16().count()
        );
        assert_eq!(place.text, spelling);
        assert_eq!(hl(&body.snippet, body.ranges_utf16[0]), spelling);
        assert!(title.found.is_none());
        assert_eq!(hl(&title.title, title.title_ranges_utf16[0]), spelling);
    }
    Ok(())
}
