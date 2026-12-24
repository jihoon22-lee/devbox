//! What a note may not do to the daemon: nest, repeat or leave open its way into seconds
//! of work or hundreds of megabytes.
use crate::links::parse_wikilinks;
use crate::reading::render_reading;
use crate::render::{Budget, ImageResult, MAX_NESTING, render_bounded};
use std::time::{Duration, Instant};

fn no_images(_src: &str) -> ImageResult {
    ImageResult::NotFound
}

/// Whether the note is drawn, which both paths must agree on, within the debug limit.
fn drawn(text: &str) -> bool {
    let started = Instant::now();
    let reading = render_reading(text, &no_images, Budget::default()).is_ok();
    let preview = render_bounded(text, &no_images, Budget::default()).is_ok();
    assert_eq!(reading, preview, "both paths: {:.80}", text);
    assert!(
        reading || started.elapsed() < Duration::from_secs(5),
        "{:?}: {:.80}",
        started.elapsed(),
        text
    );
    reading
}

fn refused(text: String) {
    assert!(!drawn(&text), "drawn: {:.80}", text);
}

#[test]
fn deep_nesting_is_refused_at_once() {
    let quotes = |n: usize| format!("{} 글\n", ">".repeat(n));
    let divs = |n: usize| format!("{}\n", "<div>".repeat(n));
    assert!(drawn(&quotes(MAX_NESTING)) && !drawn(&quotes(MAX_NESTING + 1)));
    assert!(drawn(&divs(MAX_NESTING)) && !drawn(&divs(MAX_NESTING + 1)));
    // Quotes and tags add up; a stray closing tag does not take a level back.
    refused(format!("> {}\n", "<div>".repeat(MAX_NESTING)));
    refused("<div></span>\n".repeat(MAX_NESTING + 1));
    // Elements that close themselves or need no closing tag do not count.
    assert!(drawn(
        &"<br><img><hr><p><li><td><tr>\n".repeat(MAX_NESTING + 1)
    ));
    assert!(drawn(&"<div></div>\n".repeat(MAX_NESTING + 1)));
    assert!(drawn(
        &"<!-- <div> --> <a title=\"<div>\"></a>\n\n".repeat(MAX_NESTING + 1)
    ));
    refused(quotes(50_000));
    refused(divs(50_000));
}

/// Fewer levels than the backstop's limit, so that the scanner itself has to see them.
#[test]
fn the_tags_are_read_as_the_parser_reads_them() {
    let divs = "<div>".repeat(MAX_NESTING + 1);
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
        refused(format!("{lead}{divs}\n"));
    }
    // A comment or raw text left open goes on into the next block.
    assert!(drawn(&format!("<!--\n\n<p>\n{divs}\n")));
    refused(format!("<div><textarea>\n\n<p><!--</textarea>{divs}\n"));
    // These nest, whatever the specification lets a writer leave out.
    for unit in [
        "<rt>",
        "<rp>",
        "<optgroup>",
        "<li><dd>",
        "<dt><li>",
        "<p><button>",
        "<option><b>",
    ] {
        refused(format!("{}\n", unit.repeat(MAX_NESTING + 1)));
    }
    // And these do close each other.
    for unit in [
        "<li>a",
        "<dd><dt>",
        "<option>",
        "<p>a<div></div>",
        "<li><p><span>x",
    ] {
        assert!(
            drawn(&format!("<ul>{}\n", unit.repeat(3 * MAX_NESTING / 2))),
            "{unit}"
        );
    }
    assert!(drawn(
        &"<ruby>가<rp>(<rt>a<rp>)</ruby>\n".repeat(MAX_NESTING)
    ));
}

#[test]
fn the_backstop_counts_what_the_scanner_lets_go() {
    // `</ruby>` behind an `<object>` closes nothing, though the scanner takes it to.
    refused(format!(
        "<ruby><object>{}\n",
        "<rt></ruby><ruby>".repeat(40_000)
    ));
    for unit in ["<rt>", "<optgroup>", "<li><dd>"] {
        refused(format!("{}\n", unit.repeat(40_000)));
    }
    for lead in [
        "<!--->",
        "<!-- --!>",
        "<div =\">",
        "<div><textarea><!--</textarea>",
    ] {
        refused(format!("{lead}{}\n", "<div>".repeat(40_000)));
    }
}

#[test]
fn nested_markdown_counts_too() {
    let emphasis = |n: usize| format!("{}a{}\n", "*".repeat(n), "*".repeat(n));
    // `**` is one `strong`: n stars on each side nest n / 2 deep.
    assert!(drawn(&emphasis(2 * MAX_NESTING)));
    refused(emphasis(2 * MAX_NESTING + 2));
    refused(emphasis(1024 * 1024));
    refused(format!("{}a{}\n", "![".repeat(201), "](x.png)".repeat(201)));
}

#[test]
fn placeholders_without_backticks_do_not_add_up() {
    for unit in [
        "- Vec<String>\n",
        "- Option<T> 와 <name>\n\n",
        "## Box<Error>\n\n",
        "Vec<String>\n\n",
    ] {
        assert!(drawn(&unit.repeat(5_000)), "{unit:?}");
    }
    assert!(drawn(&format!(
        "| a |\n| - |\n{}",
        "| Vec<String> |\n".repeat(5_000)
    )));
    refused(format!("글 {}\n", "<foo>".repeat(40_000)));
    refused(format!("- {}\n", "<foo>".repeat(MAX_NESTING + 1)));
    // A block inside the paragraph ends it, so what follows stays open.
    refused("글 <div></div> <foo>\n\n".repeat(MAX_NESTING + 1));
}

#[test]
fn formatting_left_open_is_not_reopened_without_bound() {
    let open: String = (0..199).map(|n| format!("<b title={n}>")).collect();
    refused(format!("<p>{open}</p><table>{}\n", "x<tr>".repeat(8_000)));
    refused(format!("<p>{open}</p>\n\n{}", "x\n\n".repeat(8_000)));
    refused(format!("<p>{open}</p>\n\n{}", "*x* ".repeat(8_000)));
    // Sixteen are enough with enough rows.
    let few: String = (0..16).map(|n| format!("<b title={n}>")).collect();
    refused(format!("<p>{few}</p><table>{}\n", "x<tr>".repeat(200_000)));
    assert!(drawn(&"<b>굵게</b> 글 <i>기울임</i>\n\n".repeat(20_000)));
}

#[test]
fn unclosed_brackets_are_read_once() {
    let text = "[".repeat(400 * 1024);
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
