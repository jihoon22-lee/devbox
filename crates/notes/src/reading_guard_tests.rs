//! What a note may not do to the daemon: nest, repeat or leave open its way into seconds
//! of work or hundreds of megabytes, or have a picture put where none was written.
use crate::links::parse_wikilinks;
use crate::nesting::check;
use crate::pace::Until;
use crate::reading::render_reading;
use crate::render::{Budget, ImageResult, MAX_NESTING, render_bounded, within_budget};
use std::time::{Duration, Instant};

/// Time enough that only depth and size can refuse, however slow the build and the machine.
const AMPLE: Duration = Duration::from_secs(120);

fn budget(time: Duration) -> Budget {
    Budget {
        time,
        ..Budget::default()
    }
}

fn no_images(_src: &str) -> ImageResult {
    ImageResult::NotFound
}

/// Whether the note is drawn, which both paths must agree on.
fn drawn(text: &str) -> bool {
    let reading = render_reading(text, &no_images, budget(AMPLE)).is_ok();
    let preview = render_bounded(text, &no_images, budget(AMPLE)).is_ok();
    assert_eq!(reading, preview, "both paths: {:.80}", text);
    reading
}

fn refused(text: String) {
    assert!(!drawn(&text), "drawn: {:.80}", text);
}

/// Whether HTML as it would be written is within the depth and the size. Both are constants,
/// so the tests go just above and below with no more input than it takes.
fn within(html: &str) -> bool {
    check(html, Until::within(AMPLE)).is_ok()
}

fn divs(n: usize) -> String {
    format!("{}\n", "<div>".repeat(n))
}

#[test]
fn elements_open_at_once_are_bounded() {
    let quotes = |n: usize| format!("{} 글\n", ">".repeat(n));
    // The paragraph in the innermost quote is one more element, and so is its text's limit.
    assert!(drawn(&quotes(MAX_NESTING)) && !drawn(&quotes(MAX_NESTING + 1)));
    assert!(drawn(&divs(MAX_NESTING + 1)) && !drawn(&divs(MAX_NESTING + 2)));
    refused(format!("> {}", divs(MAX_NESTING + 1)));
    refused("<div></span>\n".repeat(MAX_NESTING + 2));
    refused(quotes(1_000));
    for lead in [
        "<!--->",
        "<!---->",
        "<!-- --!>",
        "<div =\">",
        "<div><textarea><!--</textarea>",
        "<div><title><!--</title>",
        "<!x <!-- >",
        "</ <!-- >",
        "<svg><style>",
    ] {
        refused(format!("{lead}{}", divs(MAX_NESTING + 2)));
    }
    // A comment left open goes on into the next block, and nothing in it is an element.
    assert!(drawn(&format!("<!--\n\n<p>\n{}", divs(300))));
    // These nest, whatever the specification lets a writer leave out.
    for unit in ["<rt>", "<optgroup>", "<li><dd>", "<dt><li>", "<option><b>"] {
        refused(format!("{}\n", unit.repeat(MAX_NESTING + 2)));
    }
    // And these do close each other, or what they are in.
    for unit in [
        "<li>a",
        "<dd><dt>",
        "<option>",
        "<p><button>",
        "<p>a<div></div>",
        "<li><p><span>x",
        "<br><img><hr><p><li><td><tr>",
        "<div></div>",
        "<!-- <div> --> <a title=\"<div>\"></a>",
    ] {
        let html = format!("<ul>{}\n", unit.repeat(3 * MAX_NESTING / 2));
        assert!(within(&html), "{unit}");
    }
}

#[test]
fn ordinary_notes_with_raw_html_are_drawn() {
    let icon = "<svg viewBox=\"0 0 16 16\"><path d=\"M0 0h16v16z\"/></svg> 아이콘\n\n";
    for note in [
        format!("<ul>{}\n", "<li>item".repeat(300)),
        format!("{}\n", "<p>para".repeat(300)),
        format!("<dl>{}\n", "<dt>a<dd>b".repeat(150)),
        icon.repeat(210),
        format!("{}글\n\n{}", "<i>".repeat(150), "문단\n\n".repeat(100)),
        "- <details><summary>a</summary>b</details> Vec<String>\n".repeat(201),
        format!("{}\n<br>\n", "- [[a]] [[b]]\n".repeat(200)),
        // A table left open, then some hundred paragraphs.
        format!("<table>\n\n{}", "문단 하나\n\n".repeat(200)),
        "<b>굵게</b> 글 <a href=\"x.md\" title=t>길</a> Box<Error>\n\n".repeat(200),
        format!("| a |\n| - |\n{}", "| Vec<String> |\n".repeat(300)),
    ] {
        assert!(drawn(&note), "{:.80}", note);
    }
}

#[test]
fn tags_the_parser_ignores_or_reorders_do_not_hide_depth() {
    for unit in [
        "<div><object></div></object>",
        "<span><div></span></div>",
        "<div><table><td></div></table>",
        "<div><noscript></div></noscript>",
    ] {
        refused(format!("{}\n", unit.repeat(300)));
    }
    // Each `<div>` moves into a new `<b>`, which is not placed itself yet.
    for times in [300, 7_500] {
        refused(format!("{}\n", "<a><b><div></a>".repeat(times)));
    }
    refused("</span><hr><span>\n\n".repeat(300));
    refused(format!(
        "<svg></svg>\n{}",
        "<div><textarea></div></textarea>\n".repeat(300)
    ));
    refused("> <div><br title='\n\n</div>'>\n\n".repeat(300));
}

#[test]
fn what_is_built_is_bounded_what_is_made_again_too() {
    // Formatting elements without attributes, three of a name, all reopened in every `<p>`.
    let open: String = [
        "b", "big", "code", "em", "i", "s", "small", "strike", "strong", "tt", "u",
    ]
    .map(|name| format!("<{name}>").repeat(3))
    .concat();
    let paragraphs = |n: usize| format!("<p>{open}{}", "<p>x".repeat(n));
    assert!(within(&paragraphs(1_000)));
    assert!(!within(&paragraphs(30_000)));
}

#[test]
fn attributes_and_texts_made_again_are_built_too() {
    let long = "a".repeat(100 * 1024);
    let rows = |rows: usize| format!("<p><b title='{long}'></p><table>{}", "x<tr>".repeat(rows));
    assert!(within(&rows(1_000)));
    assert!(!within(&rows(2_000)));
    refused(format!("{}\n", rows(2_000)));
}

/// Notes on which a parser or the serializer takes far longer than their size says: each is
/// given up when its time is used up.
#[test]
fn a_costly_note_takes_no_longer_than_its_time() {
    let names: String = (0..40_000).map(|i| format!(" a{i}")).collect();
    let cell = "<td><object><b></b><b></b>".repeat(8_000);
    for (what, note) in [
        ("formatting in every cell", format!("<table><tr>{cell}\n")),
        (
            "formatting after one marker",
            format!("<td><object>{}\n", "<b></b>".repeat(60_000)),
        ),
        ("one tag of many attributes", format!("<a{names}>\n")),
        (
            "escapes the serializer reads over again",
            format!("<div>{}\n", "·&amp;".repeat(100_000)),
        ),
        (
            "emphasis never closed",
            format!("{}\n", "*a **b ".repeat(100_000)),
        ),
    ] {
        for reading in [true, false] {
            // Each of these takes several times this, in any build.
            let time = Duration::from_millis(50);
            let started = Instant::now();
            let refused = if reading {
                render_reading(&note, &no_images, budget(time)).is_err()
            } else {
                render_bounded(&note, &no_images, budget(time)).is_err()
            };
            assert!(refused, "{what}");
            // Far above the budget: what one piece takes in a debug build on a busy machine.
            let took = started.elapsed();
            assert!(took < Duration::from_secs(10), "{what}: {took:?}");
        }
    }
}

fn fit_diagrams(
    html: &str,
    diagrams: &[&str],
    total: usize,
) -> Result<(String, Vec<String>), crate::render::OverBudget> {
    within_budget(
        &|_| std::borrow::Cow::Borrowed(&ImageResult::NotFound),
        Budget {
            total,
            ..budget(AMPLE)
        },
        Until::within(AMPLE),
        |_, _| {
            Ok((
                html.to_owned(),
                diagrams.iter().map(|s| (*s).to_owned()).collect(),
            ))
        },
    )
}

#[test]
fn trimming_diagrams_counts_json_quotes_even_at_the_last_byte() {
    let original = r#"<div class="mermaid-block" data-idx="0"></div>"#;
    let marked = r#"<div class="mermaid-block" data-idx="0" data-reason="budget"></div>"#;
    let limit = crate::render::escaped_len(marked) + 3;
    let sources = ["graph TD\n가-->나\n가-->다\n가-->라\n"];
    assert_eq!(
        fit_diagrams(original, &sources, limit).expect("exactly fits"),
        (marked.to_owned(), vec![String::new()])
    );
    assert!(fit_diagrams(original, &sources, limit - 1).is_err());
}

#[test]
fn trimming_diagrams_only_marks_the_first_exact_match_and_charges_real_changes() {
    let tag = |index: &str| format!(r#"<div class="mermaid-block" data-idx="{index}"></div>"#);
    let source = "한글 \\ \"\n".repeat(16);
    let html = [tag("01"), tag("1"), tag("1"), tag("0")].join("초");
    let expected = html.replacen(
        &tag("1"),
        r#"<div class="mermaid-block" data-idx="1" data-reason="budget"></div>"#,
        1,
    );
    let limit = crate::render::escaped_len(&expected) + crate::render::escaped_len(&source) + 3 * 3;
    // A missing third placeholder must not displace the first source.
    let (body, sources) = fit_diagrams(&html, &[&source, &source, &source], limit).expect("fits");
    assert_eq!(body, expected);
    assert_eq!(sources, [source.as_str(), "", ""]);
}

/// Empty sources cannot pay for any additional markers.
#[test]
fn trimming_diagrams_takes_no_longer_than_the_time() {
    let blocks = 16_000;
    let html: String = (0..blocks)
        .map(|idx| format!("<div class=\"mermaid-block\" data-idx=\"{idx}\"></div>\n"))
        .collect();
    let tight = Budget {
        total: html.len(),
        ..budget(Duration::from_millis(50))
    };
    // This bound also allows a slow debug build to notice the exhausted budget.
    let enough = Until::within(Duration::from_secs(2));
    let trimmed = within_budget(
        &|src| std::borrow::Cow::Owned(no_images(src)),
        tight,
        Until::within(tight.time),
        |_, _| Ok((html, vec![String::new(); blocks])),
    );
    assert!(trimmed.is_err());
    assert!(enough.check().is_ok(), "trimmed on past its time");
}

#[test]
fn trimming_diagrams_fits_many_markers_in_the_normal_cpu_budget() {
    let blocks = 16_000;
    let html: String = (0..blocks)
        .map(|i| format!("<div class=\"mermaid-block\" data-idx=\"{i}\"></div>\n"))
        .collect();
    let reason = r#" data-reason="budget""#;
    let target =
        crate::render::escaped_len(&html) + blocks * (3 + crate::render::escaped_len(reason));
    let tight = Budget {
        total: target,
        ..Budget::default()
    };
    let sources = vec!["a".repeat(64); blocks];
    let (marked, sources) = within_budget(
        &|_| std::borrow::Cow::Borrowed(&ImageResult::NotFound),
        tight,
        Until::within(tight.time),
        |_, _| Ok((html, sources)),
    )
    .expect("the trimmed diagrams fit");
    assert_eq!(marked.matches(reason).count(), blocks);
    assert_eq!(sources.len(), blocks);
    assert!(sources.iter().all(String::is_empty));
    assert_eq!(crate::render::escaped_len(&marked) + blocks * 3, target);
}

#[test]
fn a_time_used_up_refuses_on_both_paths() {
    let note = "글 [[a]] <br>\n";
    assert!(render_reading(note, &no_images, budget(Duration::ZERO)).is_err());
    assert!(render_bounded(note, &no_images, budget(Duration::ZERO)).is_err());
}

/// Notes that hold much of what once was counted and costs next to nothing.
#[test]
fn long_values_comments_code_and_open_tables_are_drawn() {
    let path = format!("<svg><path d=\"{}\"/></svg>\n", "L 12 34 ".repeat(30_000));
    let log = format!(
        "<!--\n{}-->\n",
        "12:00:00 INFO key=value a=\"b c\" d e f g h i j\n".repeat(7_000)
    );
    let code = format!("```\n{}```\n", "a & b · c && d · e\n".repeat(5_000));
    let table = format!("<table>\n\n{}", "문단 하나를 적는다.\n\n".repeat(10_000));
    for note in [path, log, code, table] {
        assert!(drawn(&note), "{:.80}", note);
    }
}

#[test]
fn nested_markdown_counts_too() {
    let emphasis = |n: usize| format!("{}a{}\n", "*".repeat(n), "*".repeat(n));
    // `**` is one `strong`: n stars on each side nest n / 2 deep.
    assert!(drawn(&emphasis(2 * MAX_NESTING)));
    refused(emphasis(2 * MAX_NESTING + 2));
    refused(emphasis(10_000));
    // The text of an image is an attribute: nothing nests in what is written.
    assert!(drawn(&format!(
        "{}a{}\n",
        "![".repeat(201),
        "](x.png)".repeat(201)
    )));
}

#[test]
fn unclosed_brackets_are_read_once() {
    let text = "[".repeat(100 * 1024);
    let started = Instant::now();
    assert!(parse_wikilinks(&text).is_empty());
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    let started = Instant::now();
    assert!(drawn(&text));
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    let links = parse_wikilinks("[[a]] [[ `x` [[b\n[[c]]\n");
    let targets: Vec<&str> = links.iter().map(|l| l.target.as_str()).collect();
    assert_eq!(targets, ["a", "c"]);
}

/// Stands for the data of a picture, with the signs an HTML parser and a sanitizer would
/// count or change.
const PAYLOAD: &str = "iVBORw0KGgo/AA+A/B==";

/// Both paths, with every picture of the note found.
fn with_pictures(note: &str) -> [Option<String>; 2] {
    let loader = |_: &str| ImageResult::Inlined(format!("data:image/png;base64,{PAYLOAD}"));
    [
        render_reading(note, &loader, budget(AMPLE)),
        render_bounded(note, &loader, budget(AMPLE)),
    ]
    .map(|out| out.ok().map(|(html, _)| html))
}

#[test]
fn a_picture_comes_out_as_it_went_in() {
    let [reading, preview] = with_pictures("![그림](a.png \"제목\")\n").map(|h| h.expect("drawn"));
    let img = format!("<img src=\"data:image/png;base64,{PAYLOAD}\" alt=\"그림\" title=\"제목\">");
    assert_eq!(preview, format!("<p>{img}</p>\n"));
    assert!(reading.contains(&img), "{reading}");
}

#[test]
fn a_picture_is_put_nowhere_but_where_it_was_written() {
    let img = format!("<img src=\"data:image/png;base64,{PAYLOAD}\"");
    for note in [
        // The `<img>` written for the picture ends up in an attribute of a tag left open,
        "<p><b title='\n\n![a](a.png)\n\n'>x</p>\n",
        "- <div x=\"\n\n![a](a.png)\n",
        // in a comment, in a `<title>`, and in the text of a `<textarea>`.
        "<div>\n<!--\n\n![a](a.png)\n",
        "<div>\n<title>\n\n![a](a.png)\n",
        "<div>\n<textarea>\n\n![a](a.png)\n",
        "```\n![a](a.png)\n```\n",
    ] {
        // Nowhere but as the whole source of a picture. One note has it there: the mark
        // of the reading view ends the attribute it left open, and the `<img>` is one again.
        let [reading, preview] = with_pictures(note).map(|html| html.expect("drawn"));
        let again = usize::from(note.starts_with("- <div"));
        for (html, pictures) in [(reading, again), (preview, 0)] {
            assert_eq!(html.matches(PAYLOAD).count(), pictures, "{note:?}: {html}");
            assert_eq!(html.matches(&img).count(), pictures, "{note:?}: {html}");
        }
    }
    // A note cannot name a picture's place.
    let note = "![a](a.png)\n\n<img src=\"data:00000000000000000000000000000000:0\">\n";
    for html in with_pictures(note) {
        let html = html.expect("drawn");
        assert_eq!(html.matches(PAYLOAD).count(), 1, "{html}");
        assert!(!html.contains("data:0000"), "{html}");
    }
}

/// An attribute left open over a picture is made again in every row of a table: its data
/// is not, whatever its size.
#[test]
fn a_picture_in_an_open_tag_is_not_made_again() {
    let uri = format!("data:image/png;base64,{}", "A/".repeat(1024 * 1024));
    let loader = |_: &str| ImageResult::Inlined(uri.clone());
    let rows = "x<tr>".repeat(1_600);
    let note = format!("<p><b title='\n\n![a](a.png)\n\n'>x</p><table>{rows}\n");
    let reading = render_reading(&note, &loader, budget(AMPLE)).expect("drawn");
    let preview = render_bounded(&note, &loader, budget(AMPLE)).expect("drawn");
    for html in [reading.0, preview.0] {
        assert!(html.len() < 1024 * 1024, "{}", html.len());
    }
}

#[test]
fn inlined_images_count_against_the_answer_alone() {
    // Megabytes, and each still counts for the limit of the whole answer.
    let uri = format!("data:image/png;base64,{}", "A/".repeat(1_500_000));
    let loader = |_: &str| ImageResult::Inlined(uri.clone());
    let note = "<br>\n\n![a](a.png) ![b](b.png) ![c](c.png) ![d](d.png)\n";
    let reading = render_reading(note, &loader, budget(AMPLE)).expect("drawn");
    let preview = render_bounded(note, &loader, budget(AMPLE)).expect("drawn");
    for html in [reading.0, preview.0] {
        assert_eq!(html.matches("src=\"data:image/png").count(), 2);
        assert_eq!(html.matches("data-reason=\"budget\"").count(), 2);
    }
}
