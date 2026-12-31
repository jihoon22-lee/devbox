mod table;

use crate::fixture::*;
use crate::links::parse_wikilinks;
use crate::reading::{is_devbox_link, render_reading};
use crate::render::{Budget, ImageResult, RESPONSE_BUDGET, escaped_len, render_bounded};
use crate::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

const AWKWARD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/awkward");

fn awkward(name: &str) -> String {
    std::fs::read_to_string(format!("{AWKWARD}/{name}")).expect("fixture")
}

fn no_images(_src: &str) -> ImageResult {
    ImageResult::NotFound
}

fn preview_hash(name: &str) -> String {
    let text = awkward(name);
    let (_, body) = crate::frontmatter::parse(&text);
    let (html, mermaid) = render_bounded(body, &no_images, Budget::default()).expect("fits");
    let mut hash = Sha256::new();
    for part in std::iter::once(&html).chain(&mermaid) {
        hash.update(part.as_bytes());
        hash.update([0]);
    }
    format!("{:x}", hash.finalize())
}

fn fixture_names() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(AWKWARD)
        .expect("fixtures")
        .map(|e| e.expect("entry").file_name().into_string().expect("name"))
        .collect();
    names.sort();
    names
}

/// `render_bounded` of every fixture, recorded before the reading view was split from it.
#[rustfmt::skip]
const PREVIEWS: [(&str, &str); 17] = [
    ("bom-no-newline.md", "f84ea08aa90b5ac5a48a9d44d03bc885d31bfe747eb3c1f958a36197773e952d"),
    ("callouts.md", "f72bcbacc9358b9f83f6e8dd23c1a831488a136cad41605c9499a2fd7b2f1de8"),
    ("crlf.md", "0005f3c0717e33acbdae4aff7da27225aef981302ea0e5518c67e57c2141a861"),
    ("database.md", "31c29826cfcffa380717f85204d14f8e971f6a95850271604c6615a1991efbe4"),
    ("empty.md", "6e340b9cffb37a989ca544e6bb780a2c78901d3fb33738768511a30617afa01d"),
    ("fence-open.md", "d1b91185759bdd8f2a97297bad9efa9217707fefcbd14735387c63a554f491bb"),
    ("fences.md", "60eb0084feb72cf6e5e79d744c7cb5b75af8d15026be496ff04c8836bd012057"),
    ("front-open.md", "09e67a5900e5d4d7aec0968b9689ea68be65869715eae2c61db26cac7c0ab96f"),
    ("front.md", "77ab37653836e839de055e0990c7bf6ff5bb469bbc5e0cdd8867819636bb1ad5"),
    ("html.md", "284bdea1ad947481f48b88f554d57ee696d0179345384a436578771af3decb0c"),
    ("images.md", "a0e5c32a492ead92a7d40445dd0c6508131d1f1b4f20e594f316e1deae20e0dc"),
    ("links.md", "33daa74cee8a460fc937c00c359bdc6b684d502a8d1e2b46d6a1e47aaa28e526"),
    ("lists.md", "55b79a2d5f23c473f74d18889cae0a4f26dc38f74998b5fe215e2f6488779c6d"),
    ("mixed-eol.md", "78b497688176f8855498a3079e6630d4a748311a460328df52aae5bc1df889f6"),
    ("mixed.md", "e8bbeae1d3403f658adf33f948ac9dd0adcc4930fa4d91f938eb6ae0e1f9557f"),
    ("rules.md", "e4685f07eafff63aba9eb7235cf95b91cf5dd69ca1266c21305bf54209412320"),
    ("tables.md", "e5f1d87f9d090a931352422e225c5c07dda399bda4267e6d93324c2f92fcb50a"),
];

#[test]
fn project_previews_keep_their_bytes() {
    assert_eq!(fixture_names(), PREVIEWS.map(|(name, _)| name));
    for (name, hash) in PREVIEWS {
        assert_eq!(preview_hash(name), hash, "{name}");
    }
}

fn reading(text: &str) -> String {
    render_reading(text, &no_images, Budget::default())
        .expect("fits")
        .0
}

fn preview(text: &str) -> String {
    let (_, body) = crate::frontmatter::parse(text);
    render_bounded(body, &no_images, Budget::default())
        .expect("fits")
        .0
}

/// The values of one attribute, in document order.
fn values(html: &str, name: &str) -> Vec<String> {
    html.split(&format!(" {name}=\""))
        .skip(1)
        .map(|rest| rest[..rest.find('"').expect("closing quote")].to_owned())
        .collect()
}

fn positions(html: &str) -> Vec<usize> {
    values(html, "data-at")
        .iter()
        .map(|v| v.parse().expect("number"))
        .collect()
}

/// UTF-16 offset of the only occurrence of `needle`.
fn at(text: &str, needle: &str) -> usize {
    assert_eq!(text.matches(needle).count(), 1, "{needle:?}");
    text[..text.find(needle).expect("needle")]
        .encode_utf16()
        .count()
}

fn has_nonce(html: &str) -> bool {
    html.split(|c: char| !c.is_ascii_hexdigit())
        .any(|run| run.len() >= 32)
}

/// Removes `<span {name}="…"></span>` and the given tail.
fn without_span(mut html: String, name: &str, tail: &str) -> String {
    let open = format!("<span {name}=\"");
    let close = format!("\"></span>{tail}");
    while let Some(start) = html.find(&open) {
        let end = start + html[start..].find(&close).expect("mark") + close.len();
        html.replace_range(start..end, "");
    }
    html
}

/// The four marks and the line breaks taken out, from either path alike.
fn unmarked(html: String) -> String {
    let mut html = without_span(without_span(html, "data-at", "\n"), "data-task", "");
    for side in ["left", "center", "right"] {
        html = html.replace(&format!(" align=\"{side}\""), "");
    }
    html.replace("<br>\n", "\n")
}

#[test]
fn without_marks_a_note_reads_as_before() {
    let mut texts: Vec<(String, String)> = fixture_names()
        .into_iter()
        .map(|name| (name.clone(), awkward(&name)))
        .filter(|(_, text)| !text.contains("[[") && !text.contains("devbox:"))
        .collect();
    assert!(texts.len() >= 14, "{}", texts.len());
    // A diagram ends without a newline: what follows must not move.
    for next in [
        "글",
        "## 제목",
        "***",
        "| a |\n| - |",
        "- 가",
        "> 인용",
        "<div>x</div>",
        "```\nc\n```",
    ] {
        let text = format!("```mermaid\nA\n```\n{next}\n");
        texts.push((text.clone(), text));
    }
    for (name, text) in texts {
        assert_eq!(unmarked(reading(&text)), unmarked(preview(&text)), "{name}");
    }
}

#[test]
fn every_block_says_where_it_starts() {
    let text = "---\ntitle: 😀\n---\n# 제목 😀\n\n- 가\n\t- 나\n\n> 인용 👨‍👩‍👧‍👦\n>\n> 둘째\n\n\
                | 표 |\n| - |\n| 1 |\n\n<details>\n<summary>접기</summary>\n\n안쪽 문단\n\n</details>\n\n\
                \x20\x20<div>원시</div>\n\n***\n\n  들여 쓴 문단\n\n    코드\n\n```\n울타리\n```\n\n\
                각주[^1]\n\n[^1]: 설명\n";
    let expected: Vec<usize> = [
        "# 제목",
        "- 가",
        "> 인용",
        "| 표",
        "<details>",
        "안쪽 문단",
        "</details>",
        "<div>",
        "***",
        "들여 쓴",
        "코드\n\n```",
        "```\n울타리",
        "각주[",
        "[^1]: ",
    ]
    .into_iter()
    .map(|needle| at(text, needle))
    .collect();
    let found = positions(&reading(text));
    assert_eq!(found, expected);
    assert!(found.windows(2).all(|pair| pair[0] < pair[1]));
    // CRLF counts one, as the editor counts it.
    assert_eq!(positions(&reading(&text.replace('\n', "\r\n"))), expected);
}

#[tokio::test]
async fn a_crlf_file_is_marked_in_the_text_the_document_reads() -> T {
    let n = fixture(&[("note.md", "x\n")]).await;
    let raw = awkward("bom-no-newline.md");
    n.write("note.md", raw.as_bytes());
    let out = n
        .svc
        .render(RenderNote {
            check_images: None,
            path: Some("note.md".into()),
            text: None,
        })
        .await
        .map_err(|e| format!("{e:?}"))?;
    let read = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    assert_eq!(
        positions(&out.html),
        [at(&read, "# 본문"), at(&read, "마지막 줄바꿈")]
    );
    Ok(())
}

#[test]
fn neighbours_are_read_as_listed() {
    #[derive(serde::Deserialize)]
    struct Neighbours {
        blocks: BTreeMap<String, String>,
        joined: BTreeMap<String, Vec<String>>,
    }
    let n: Neighbours =
        serde_json::from_str(include_str!("../tests/fixtures/neighbours.json")).expect("json");
    assert_eq!(n.blocks.len() * n.blocks.len(), 196);
    let mut wrong = Vec::new();
    for (above, upper) in &n.blocks {
        for (below, lower) in &n.blocks {
            // A first line `---` would open front matter: an empty line keeps it a rule.
            let lead = if upper.starts_with("---") { "\n" } else { "" };
            let text = format!("{lead}{upper}\n{lower}\n");
            let from = lead.len() + upper.encode_utf16().count() + 1;
            let line = lower.split('\n').next().unwrap_or_default();
            let starts = from..from + line.encode_utf16().count();
            let joined = !positions(&reading(&text))
                .iter()
                .any(|p| starts.contains(p));
            if joined != n.joined[above].contains(below) {
                wrong.push(format!("{above} + {below}: joined = {joined}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_cell_keeps_its_side() {
    let html = reading(
        "| a | b | c | d |\n| :-- | :-: | --: | --- |\n| 1 | 2 | 3 | 4 |\n| 5 |\n\n\
         <table><tr><td align=\"right\">원시</td></tr></table>\n",
    );
    for cell in [
        "<th align=\"left\">a</th>",
        "<th align=\"center\">b</th>",
        "<th align=\"right\">c</th>",
        "<th>d</th>",
        "<td align=\"left\">1</td>",
        "<td align=\"center\">2</td>",
        "<td align=\"right\">3</td>",
        "<td>4</td>",
        "<td align=\"left\">5</td>",
        "<td align=\"center\"></td>",
        "<td align=\"right\"></td>",
        "<td></td>",
        "<td align=\"right\">원시</td>",
    ] {
        assert!(html.contains(cell), "{cell} in {html}");
    }
}

#[test]
fn a_task_points_at_its_bracket() {
    let text = "😀\n\n- [ ] 가\n\n* [x] 나\n\n+ [X] 다\n\n1) [ ] 라\n\n> - [ ] 마\n\n- 바\n\t- [x] 사\n\n\
                - [ ]글\n\n```\n- [ ] 코드\n```\n\n`- [ ] 코드`\n\n\
                -\t\t[ ] 아\n\n* \t\t[x] 자\n\n1.\t\t[ ] 차\n\n> -\t\t[ ] 카\n";
    let expected: Vec<String> = [
        ("[ ] 가", 0),
        ("[x] 나", 1),
        ("[X] 다", 1),
        ("[ ] 라", 0),
        ("[ ] 마", 0),
        ("[x] 사", 1),
        ("[ ] 아", 0),
        ("[x] 자", 1),
        ("[ ] 차", 0),
        ("[ ] 카", 0),
    ]
    .into_iter()
    .map(|(needle, on)| format!("{}:{on}", at(text, needle)))
    .collect();
    let html = reading(text);
    assert_eq!(values(&html, "data-task"), expected);
    assert!(!html.contains("<input"), "{html}");
}

#[test]
fn raw_html_cannot_make_a_mark() {
    let forged = "<div data-at=\"5\">가</div>\n\n<span data-task=\"1:1\">나</span>\n\n\
                  <a data-wiki=\"비밀\">다</a>\n\n<input type=\"checkbox\" checked>\n\n\
                  <div data-at=\"00000000000000000000000000000000:5\">라</div>\n";
    let html = reading(forged);
    assert!(!has_nonce(&html), "{html}");
    // Only the renderer's own block marks: one per block, none with the forged value.
    assert_eq!(values(&html, "data-at").len(), 5, "{html}");
    assert!(!html.contains("data-at=\"5\""), "{html}");
    for banned in ["data-task", "data-wiki", "<input", "비밀"] {
        assert!(!html.contains(banned), "{banned} in {html}");
    }

    let inlined = |_: &str| ImageResult::Inlined("data:image/png;base64,AAAA".into());
    let text = "![앞 [[안|이름]] 뒤](a.png)\n";
    for load in [&inlined as &dyn Fn(&str) -> ImageResult, &no_images] {
        let (html, _) = render_reading(text, load, Budget::default()).expect("fits");
        assert!(html.contains("앞 이름 뒤"), "{html}");
        assert!(!html.contains("data-wiki") && !has_nonce(&html), "{html}");
    }

    let rest = "\n\n# 제목\n\n- [ ] 할 일 [[노트]]\n";
    let mut texts: Vec<String> = [
        "title",
        "xmp",
        "iframe",
        "noembed",
        "noframes",
        "noscript",
        "plaintext",
    ]
    .iter()
    .map(|tag| format!("<{tag}>{rest}"))
    .collect();
    texts.push(format!("글 <title> 글{rest}"));
    texts.push(format!("글 <textarea> 글{rest}"));
    for text in texts {
        let html = reading(&text);
        for banned in ["data-at", "data-task", "data-wiki"] {
            assert!(!html.contains(banned), "{banned} for {text:?}: {html}");
        }
        assert!(!has_nonce(&html), "{text:?}: {html}");
        assert!(html.contains("할 일"), "{text:?}: {html}");
    }
}

#[test]
fn only_our_own_classes_survive() {
    let overlay = "<div class=\"_overlay_133ad_1\"></div><div class=\"_content_133ad_8\">\
                   <h2>세션이 끝났습니다</h2><a href=\"https://example.com\">다시 열기</a></div>\n\n\
                   <p class=\"footnote-definition _x\">남는 이름</p>\n";
    let own = "```rust\nfn main() {}\n```\n\n```mermaid\nA\n```\n\n![없음](x.png)\n\n각[^1]\n\n[^1]: 설명\n";
    for render in [reading as fn(&str) -> String, preview] {
        let html = render(overlay);
        assert!(
            !html.contains("_overlay") && !html.contains("_content"),
            "{html}"
        );
        assert!(html.contains("<div></div><div>"), "{html}");
        assert!(html.contains("<h2>세션이 끝났습니다</h2>"), "{html}");
        assert!(html.contains("다시 열기</a>"), "{html}");
        assert!(html.contains("<p class=\"footnote-definition\">"), "{html}");
        let html = render(own);
        for class in [
            "language-rust",
            "mermaid-block",
            "md-image-missing",
            "footnote-reference",
            "footnote-definition",
            "footnote-definition-label",
        ] {
            assert!(
                html.contains(&format!("class=\"{class}\"")),
                "{class}: {html}"
            );
        }
    }
}

#[test]
fn a_single_line_break_shows() {
    for text in ["가\n나\n", "- 가\n  나\n", "> 가\n> 나\n"] {
        assert!(reading(text).contains("가<br>\n나"), "{text:?}");
        let html = preview(text);
        assert!(html.contains("가\n나") && !html.contains("<br"), "{html}");
    }
}

#[tokio::test]
async fn a_long_render_leaves_the_daemon_answering() -> T {
    let n = fixture(&[("note.md", "x\n")]).await;
    let text = "글 [^1] **굵게** `code`\n\n".repeat(4_000);
    let render = n.svc.render(RenderNote {
        check_images: None,
        path: None,
        text: Some(text),
    });
    tokio::pin!(render);
    // On this one-thread runtime nothing else runs while a render holds the thread.
    let mut answered = 0;
    loop {
        tokio::select! {
            biased;
            out = &mut render => {
                out.map_err(|e| format!("{e:?}"))?;
                break;
            }
            tags = n.svc.tags(NoParams {}) => {
                tags.map_err(|e| format!("{e:?}"))?;
                answered += 1;
            }
        };
    }
    assert!(answered > 0);
    Ok(())
}

#[test]
fn only_real_devbox_links_survive() {
    let good = ["devbox:task/abc123", "devbox:run/0a", "devbox:project/p9"];
    let bad = [
        "devbox:open/x",
        "devbox:Task/a",
        "devbox:task/A",
        "devbox:task/a/b",
        "devbox:task/a?x=1",
        "devbox:task/a#y",
    ];
    for href in good {
        assert!(is_devbox_link(href), "{href}");
    }
    for href in bad {
        assert!(!is_devbox_link(href), "{href}");
    }
    assert!(is_devbox_link(&format!("devbox:run/{}", "a".repeat(64))));
    assert!(!is_devbox_link(&format!("devbox:run/{}", "a".repeat(65))));
    assert!(!is_devbox_link("devbox:run/"));
    let text: String = good
        .iter()
        .chain(&bad)
        .map(|href| format!("[열기]({href}) <a href=\"{href}\">원시</a>\n\n"))
        .collect();
    let text = text
        + "<blockquote cite=\"devbox:open/x\">q</blockquote>\n\n![i](devbox:task/a)\n\n<area href=\"devbox:task/a\">\n";
    let html = reading(&text);
    let expected: Vec<&str> = good.iter().flat_map(|href| [*href, *href]).collect();
    assert_eq!(values(&html, "href"), expected, "{html}");
    assert!(!html.contains("cite=") && !html.contains("src="), "{html}");
    let html = preview(&text);
    assert!(!html.contains("href=\"devbox:"), "{html}");
}

#[test]
fn wiki_links_follow_the_index() {
    let text = awkward("links.md");
    let html = reading(&text);
    let targets = values(&html, "data-wiki");
    assert_eq!(
        targets,
        [
            "노트",
            "노트",
            "노트#제목",
            "#같은 노트",
            "노트",
            "빈 이름",
            "표"
        ],
        "{html}"
    );
    let index = parse_wikilinks(&text);
    // Left out: the embed, the web link, the defined reference, the table's alias,
    // the name inside a Markdown link, `../`.
    assert_eq!(index.len(), targets.len() + 6);
    for name in [
        ">노트</a> 그리고",
        ">이름</a>, ",
        ">노트#제목</a>",
        ">#같은 노트</a>",
        "><strong>굵은</strong> 이름</a>",
        ">빈 이름</a>.",
    ] {
        assert!(html.contains(name), "{name} in {html}");
    }
    assert!(html.contains("![[끼움]]"), "{html}");
    assert!(
        html.contains("<a href=\"https://example.com/one\" rel=\"noopener noreferrer\">[1]</a>"),
        "{html}"
    );
    assert!(
        html.contains("[<a href=\"https://example.com/two\""),
        "{html}"
    );
    assert!(html.contains("[[노트|이름]]"), "{html}");
    assert!(
        html.contains("[[../밖]] [[막음]] <code>[[코드]]</code>"),
        "{html}"
    );
}

#[test]
fn a_large_note_stays_inside_the_budget() {
    // A debug build's size; 2 MiB, the largest note, was run by hand.
    const LARGE: usize = 256 * 1024;
    let repeated = |names: &[&str]| {
        let block: String = names.iter().map(|name| awkward(name) + "\n\n").collect();
        let mut text = block.repeat(LARGE / block.len());
        text.push_str(&"a".repeat(LARGE - text.len()));
        text
    };
    let inside = |text: &str| {
        let (html, mermaid) =
            render_reading(text, &no_images, Budget::default()).expect("inside the budget");
        let size = escaped_len(&html) + mermaid.iter().map(|m| escaped_len(m)).sum::<usize>();
        assert!(size <= RESPONSE_BUDGET, "{size}");
        positions(&html).len()
    };
    let all = PREVIEWS.map(|(name, _)| name);
    let started = Instant::now();
    inside(&repeated(&all));
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    // Some files leave something open that swallows the rest, so this text, without them,
    // is marked all the way. Its time is held against the unmarked rendering of the same
    // text, because a clock limit would measure the machine's load.
    let closed: Vec<&str> = all
        .into_iter()
        .filter(|name| !["html.md", "fence-open.md"].contains(name))
        .collect();
    let text = repeated(&closed);
    let started = Instant::now();
    preview(&text);
    let unmarked = started.elapsed();
    let started = Instant::now();
    assert!(inside(&text) > 1_000);
    let marked = started.elapsed();
    assert!(marked < unmarked * 4, "{marked:?} against {unmarked:?}");
}

#[test]
fn the_daily_note_hides_its_marker_lines() {
    let html = reading(&awkward("html.md"));
    assert!(!html.contains("devbox:summary") && !html.contains("devbox:api-response"));
    assert!(
        html.contains("요약한 일") && html.contains("응답으로 붙인 글"),
        "{html}"
    );
}

#[test]
fn awkward_files_keep_their_line_endings() {
    let crlf = awkward("crlf.md");
    assert_eq!(crlf.matches('\n').count(), crlf.matches("\r\n").count());
    let mixed = awkward("mixed-eol.md");
    let pairs = mixed.matches("\r\n").count();
    assert!(pairs > 0);
    assert!(mixed.matches('\n').count() > pairs && mixed.matches('\r').count() > pairs);
    assert!(awkward("bom-no-newline.md").starts_with("\u{feff}---\r\n"));
}

#[test]
fn a_link_the_user_wrote_stays_a_link() {
    for text in [
        "[[a]](x.md)\n",
        "[[a]](<b c.md>)\n",
        "[[a]](#part)\n",
        "[[a]][r]\n\n[r]: x.md\n",
        "[보통 [[안쪽]] 링크](x.md)\n",
        "[a <https://x.y> [[b]] c](z.md)\n",
    ] {
        let html = reading(text);
        assert!(!html.contains("data-wiki"), "{text:?}: {html}");
        let links = 1 + usize::from(text.contains("<https"));
        assert_eq!(values(&html, "href").len(), links, "{text:?}: {html}");
    }
    assert_eq!(values(&reading("[[a]] (x.md)\n"), "data-wiki"), ["a"]);
}

#[test]
fn a_table_alias_of_a_heading_stays_text() {
    let html = reading("| 가 |\n| - |\n| [[노트#제목\\|이름]] |\n| [[#제목\\|이름]] |\n");
    assert!(!html.contains("data-wiki"), "{html}");
}

#[test]
fn a_wiki_link_takes_no_address_from_an_unfinished_tag() {
    let html = reading("- <!----><a href=\"https://example.com\"\n  [[노트]]\n");
    for tag in html.split('<').filter(|tag| tag.contains("data-wiki=")) {
        let tag = &tag[..tag.find('>').expect("tag end")];
        assert!(!tag.contains("href="), "{html}");
    }
    assert_eq!(values(&html, "data-wiki"), ["노트"], "{html}");
}

#[test]
fn a_comment_left_open_keeps_what_it_hides() {
    for text in ["> <!--\n\n본문 [[a]] 뒤 글\n", "- <!--\n\n[[a]] 뒤 글\n"] {
        let (html, plain) = (reading(text), preview(text));
        assert!(![html, plain].concat().contains("뒤 글"), "{text:?}");
    }
}
