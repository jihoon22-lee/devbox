use crate::adapter::rpc::grown::{Change, Grown};

fn line(n: u32) -> String {
    format!("{n:04} {}\n", "x".repeat(60))
}

fn lines(numbers: std::ops::RangeInclusive<u32>) -> String {
    numbers.map(line).collect()
}

/// What `after` gives once `before` was seen.
fn then<'a>(before: &str, after: &'a str) -> Change<'a> {
    let mut grown = Grown::default();
    grown.step(before);
    grown.step(after)
}

#[test]
fn a_growing_output_gives_only_what_is_new() {
    let mut grown = Grown::default();
    for (text, change) in [
        ("", Change::Same),
        ("one\n", Change::More("one\n")),
        ("one\n", Change::Same),
        ("", Change::Same),
        ("one\ntwo", Change::More("two")),
        ("one\ntwo\nthree\n", Change::More("\nthree\n")),
    ] {
        assert_eq!(grown.step(text), change, "{text:?}");
    }
}

#[test]
fn a_window_that_moved_is_joined() {
    assert_eq!(line(1).len(), 66);
    let before = lines(1..=9) + "par";
    let after = lines(5..=9) + "partial\nz";
    assert_eq!(then(&before, &after), Change::More("tial\nz"));

    let korean = |n: u32| format!("{n:04} {}\n", "가".repeat(20));
    let before = (1..=9).map(korean).collect::<String>() + "끝";
    let after = (5..=9).map(korean).collect::<String>() + "끝말\n";
    assert_eq!(then(&before, &after), Change::More("말\n"));

    let same = "x\n".repeat(200);
    assert_eq!(then(&same, &"x\n".repeat(201)), Change::More("x\n"));
    // Which of the equal lines are new cannot be told: showing less is better.
    let before = "a\n".to_owned() + &same;
    assert_eq!(then(&before, &"x\n".repeat(202)), Change::Same);

    // What was remembered is no longer in the window.
    let before = lines(1..=9) + "par";
    let after = lines(8..=9) + "partial\nz";
    assert_eq!(then(&before, &after), Change::All);
    // There was no line to find.
    assert_eq!(then("abc", "bcd"), Change::All);
    // The end that was seen is not there, and the next step goes on from the new text.
    let mut grown = Grown::default();
    grown.step("a\nb\n");
    assert_eq!(grown.step("x\ny\n"), Change::All);
    assert_eq!(grown.step("x\ny\nz\n"), Change::More("z\n"));
    // The place after the old last line is inside a character.
    assert_eq!(then("q\nab", "a\nq\n가"), Change::All);
}

#[test]
fn the_saved_form_holds_no_output() {
    let mut grown = Grown::default();
    grown.step("secret output\nsecret rest");
    let saved = serde_json::to_string(&grown).expect("save");
    assert!(!saved.contains("secret"), "{saved}");
    let mut grown: Grown = serde_json::from_str(&saved).expect("load");
    let next = "secret output\nsecret rest and more";
    assert_eq!(grown.step(next), Change::More(" and more"));
}
