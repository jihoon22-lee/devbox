//! Answers in the shape omp takes, which counts what the card does not show.

use super::*;

fn data(html: &str, values: &[&str]) -> Value {
    let (mut drive, _) = asked(form(html));
    answer(&mut drive, &[("a", values)])["data"].clone()
}

#[test]
fn a_dropped_control_or_option_still_counts_for_the_shape() {
    let cases = [
        (
            "<input type=checkbox name=a value=1 disabled><input type=checkbox name=a value=2>",
            "2",
        ),
        (
            "<select name=a multiple><option value=x disabled>x</option><option value=y>y</option></select>",
            "y",
        ),
        (
            "<select name=a multiple><option value=x>one</option><option value=x>two</option></select>",
            "x",
        ),
    ];
    for (html, value) in cases {
        assert_eq!(data(html, &[value]), json!({"a": [value]}), "{html}");
    }
}

#[test]
fn a_disabled_control_still_counts_for_free_text() {
    let two = "<input type=radio name=a value=1> A <input type=radio name=a value=2> B ";
    let cases = [
        (
            format!("{two}<label><input type=radio name=a value=3 disabled> Other</label>"),
            false,
        ),
        (
            format!("{two}<input type=radio name=a value=3 disabled> Other"),
            false,
        ),
        (
            "<input type=radio name=a value=1> A <input type=radio name=a value=2 disabled> B"
                .into(),
            true,
        ),
    ];
    for (html, other) in cases {
        let (_, card) = asked(form(&html));
        assert_eq!(read(&card).1[0].other, other, "{html}");
    }
    // Looking at the name of a disabled control takes nothing from the text.
    let html = format!("{two}<input type=radio name=a value=3 disabled> Other");
    let (_, card) = asked(form(&html));
    assert_eq!(read(&card).0, "Other");
}

#[test]
fn an_odd_field_in_one_block_leaves_the_others() {
    let mut drive = chat();
    fed(&mut drive, json!({"type": "agent_start"}));
    let content = json!([
        {"type": "text", "text": "x", "name": null},
        "not a block",
        {"type": "toolCall", "id": "c", "name": "ask"},
    ]);
    let message = json!({"role": "assistant", "content": content});
    fed(
        &mut drive,
        json!({"type": "message_end", "message": message}),
    );
    let step = fed(&mut drive, form("<input name=a>"));
    assert_eq!(
        request_of(&step.events).answers,
        [ChatChoice::RefuseAndStop]
    );
}
