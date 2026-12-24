//! What a note may not do to the daemon: nest, repeat or leave open its way into seconds
//! of work or hundreds of megabytes.
use crate::links::parse_wikilinks;
use crate::nesting::check;
use crate::reading::render_reading;
use crate::render::{Budget, ImageResult, MAX_NESTING, render_bounded};
use std::time::{Duration, Instant};

fn no_images(_src: &str) -> ImageResult {
    ImageResult::NotFound
}

/// Whether the note is drawn, which both paths must agree on.
fn drawn(text: &str) -> bool {
    let reading = render_reading(text, &no_images, Budget::default()).is_ok();
    let preview = render_bounded(text, &no_images, Budget::default()).is_ok();
    assert_eq!(reading, preview, "both paths: {:.80}", text);
    reading
}

fn refused(text: String) {
    assert!(!drawn(&text), "drawn: {:.80}", text);
}

/// Whether HTML as it would be written is within every limit. The limits are constants, so
/// the tests go just above and below each with no more input than it takes; the notes of
/// megabytes that led to them are too slow for a debug build's test run.
fn within(html: &str) -> bool {
    check(html, true).is_ok()
}

fn divs(n: usize) -> String {
    format!("{}\n", "<div>".repeat(n))
}

/// `n` bold tags that are not alike, which the parser therefore keeps all of.
fn bold(n: usize, inside: &str) -> String {
    (0..n).map(|i| format!("<b title={i}>{inside}")).collect()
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
    refused("</span><hr><span>\n\n".repeat(300));
    refused(format!(
        "<svg></svg>\n{}",
        "<div><textarea></div></textarea>\n".repeat(300)
    ));
    refused("> <div><br title='\n\n</div>'>\n\n".repeat(300));
}

#[test]
fn elements_are_bounded_those_made_again_too() {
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
fn formatting_made_again_in_every_row_is_bounded() {
    let rows = |rows: usize| format!("<p>{}</p><table>{}", bold(199, ""), "x<tr>".repeat(rows));
    assert!(within(&rows(100)));
    assert!(!within(&rows(2_000)));
    // The same in a note, through both paths.
    let inside = bold(199, "<object></object>");
    refused(format!("<p>{inside}</p><table>{}\n", "x<tr>".repeat(2_000)));
}

#[test]
fn attributes_written_again_are_bounded() {
    let rows = |rows: usize| {
        let long = "a".repeat(100 * 1024);
        format!("<p><b title='{long}'></p><table>{}", "x<tr>".repeat(rows))
    };
    assert!(within(&rows(70)));
    assert!(!within(&rows(90)));
    refused(format!("{}\n", rows(90)));
}

#[test]
fn moves_in_front_of_a_table_are_bounded() {
    let breaks = |n: usize| format!("<table>{}", "<br>".repeat(n));
    assert!(within(&breaks(19_000)));
    assert!(!within(&breaks(21_000)));
}

#[test]
fn attributes_compared_over_and_over_are_bounded() {
    // Every `<b>` is set against all that are open, attribute by attribute.
    let tags = |n: usize| format!("{}{}", bold(199, ""), "<b></b>".repeat(n));
    assert!(within(&tags(1_000)));
    assert!(!within(&tags(30_000)));
    // And every `<html>` against what the root already has.
    let names: String = (0..2_000).map(|i| format!(" a{i}")).collect();
    assert!(!within(&format!(
        "<html{names}>{}",
        "<html b>".repeat(120_000)
    )));
}

#[test]
fn one_tag_cannot_go_on_without_bound() {
    // What could separate attributes counts, so spaces in a value cost none of the time.
    let tag = |spaces: usize| format!("<a title='{}'>", " ".repeat(spaces));
    assert!(within(&tag(49_000)));
    assert!(!within(&tag(51_000)));
    assert!(!within(&format!("<a></a{}>", " x".repeat(51_000))));
    assert!(!within(&tag(36_000).repeat(2)));
    refused(format!("{}\n", tag(51_000)));
    // A long comment is not a tag, though nothing comes out of it until it ends.
    assert!(within(&format!("<!-- {}-->", "word ".repeat(40_000))));
}

#[test]
fn escapes_the_serializer_would_read_over_again_are_bounded() {
    // Each `&` looks ahead over all the text for a `<` or `>`.
    let text =
        |escape: &str, rest: usize| format!("{}{}", escape.repeat(100_000), "x".repeat(rest));
    for escape in ["\u{a0}", "·"] {
        assert!(
            !within(&format!("<div>{}", text(escape, 700_000))),
            "{escape}"
        );
    }
    assert!(!within(&format!("<a title='{}'>", text("&", 700_000))));
    // With no tag in the note: the text alone calls for the count.
    assert!(check(&format!("<p>{}</p>", text("&amp;", 700_000)), false).is_err());
    assert!(check(&format!("<p>{}</p>", text("&amp;", 400_000)), false).is_ok());
    // Signs that end the look themselves, and prose with its lines, cost nothing to speak of.
    let code = "    if a &lt; b &amp;&amp; c &gt; d\n".repeat(2_000);
    assert!(within(&format!("<pre><code>{code}</code></pre>")));
    assert!(drawn(&"가·나·다 & 라&amp;마 <br>\n\n".repeat(200)));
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

#[test]
fn inlined_images_are_not_counted_against_a_note_with_a_tag() {
    // Far more separators than one tag may hold, and more bytes than all attributes may.
    let uri = format!("data:image/png;base64,{}", "A/".repeat(1_500_000));
    let loader = |_: &str| ImageResult::Inlined(uri.clone());
    let note = "<br>\n\n![a](a.png) ![b](b.png) ![c](c.png) ![d](d.png)\n";
    let reading = render_reading(note, &loader, Budget::default()).expect("drawn");
    let preview = render_bounded(note, &loader, Budget::default()).expect("drawn");
    for html in [reading.0, preview.0] {
        assert_eq!(html.matches("src=\"data:image/png").count(), 2);
        assert_eq!(html.matches("data-reason=\"budget\"").count(), 2);
    }
}
