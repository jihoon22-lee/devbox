use crate::adapter::rpc::handed::Handed;

fn queue(handed: &mut Handed, texts: &[&str]) {
    let texts: Vec<String> = texts.iter().map(|&text| text.to_owned()).collect();
    handed.queue(&texts);
}

fn some(instruction: &str) -> Option<String> {
    Some(instruction.to_owned())
}

#[test]
fn a_steer_is_known_by_its_own_text() {
    let mut handed = Handed::default();
    handed.sent("s1", "go left");
    assert!(!handed.stands("s1") && !handed.left() && !handed.any());
    queue(&mut handed, &["go left"]);
    assert!(handed.stands("s1") && handed.left() && handed.any());
    assert_eq!(handed.said("go right"), None);
    assert_eq!(handed.said("go left"), some("s1"));
    assert_eq!(handed.said("go left"), None);
    assert!(!handed.stands("s1") && !handed.left() && !handed.any());
    assert!(!handed.forget("s1"));

    // One the tool never queued can still be forgotten, once.
    handed.sent("s2", "stop");
    assert!(handed.forget("s2"));
    assert!(!handed.forget("s2"));
    assert_eq!(handed.said("stop"), None);
}

#[test]
fn a_text_an_extension_changed_is_still_ours() {
    let mut handed = Handed::default();
    handed.sent("s1", "plain");
    queue(&mut handed, &["CHANGED plain"]);
    handed.confirm("s1");
    assert_eq!(handed.said("plain"), None);
    assert_eq!(handed.said("CHANGED plain"), some("s1"));
}

#[test]
fn two_steers_sent_at_once_keep_their_own_texts() {
    let mut handed = Handed::default();
    handed.sent("s20", "change the steer");
    handed.sent("s21", "plain steer");
    queue(&mut handed, &["CHANGED change the steer"]);
    queue(&mut handed, &["CHANGED change the steer", "plain steer"]);
    handed.confirm("s20");
    queue(&mut handed, &["plain steer"]);
    assert_eq!(handed.said("CHANGED change the steer"), some("s20"));
    queue(&mut handed, &[]);
    assert_eq!(handed.said("plain steer"), some("s21"));
}

#[test]
fn a_text_of_an_extension_is_not_taken_for_ours() {
    let mut handed = Handed::default();
    handed.sent("s1", "mine");
    queue(&mut handed, &["theirs"]);
    queue(&mut handed, &["theirs", "mine"]);
    assert_eq!(handed.said("theirs"), None);
    assert_eq!(handed.said("mine"), some("s1"));
}

#[test]
fn equal_texts_are_taken_in_order() {
    let mut handed = Handed::default();
    handed.sent("s1", "again");
    handed.sent("s2", "again");
    queue(&mut handed, &["again"]);
    assert!(handed.stands("s1") && !handed.stands("s2"));
    queue(&mut handed, &["again", "again"]);
    assert!(handed.stands("s2"));
    assert_eq!(handed.said("again"), some("s1"));
    assert_eq!(handed.said("again"), some("s2"));
}

#[test]
fn what_comes_back_is_named() {
    let mut handed = Handed::default();
    handed.sent("first", "a");
    handed.sent("second", "b");
    queue(&mut handed, &["a", "b"]);
    let back: Vec<String> = ["b", "stranger", "a"].map(str::to_owned).into();
    assert_eq!(handed.given_back(&back), ["second", "first"]);
    assert!(!handed.any());
}

#[test]
fn a_text_that_left_without_a_word_is_gone() {
    let mut handed = Handed::default();
    handed.sent("s1", "a");
    // Not queued yet, so it did not leave.
    handed.sent("s2", "b");
    queue(&mut handed, &["a"]);
    assert!(handed.gone().is_empty());
    queue(&mut handed, &[]);
    assert!(!handed.left());
    assert!(handed.any());
    assert_eq!(handed.gone(), ["s1"]);
    assert!(!handed.any());
    assert!(handed.forget("s2"));
}

#[test]
fn the_saved_form_holds_no_text() {
    let mut handed = Handed::default();
    handed.sent("s1", "secret sent");
    queue(&mut handed, &["secret queued"]);
    handed.confirm("s1");
    let saved = serde_json::to_string(&handed).expect("save");
    assert!(!saved.contains("secret"), "{saved}");
    let mut handed: Handed = serde_json::from_str(&saved).expect("load");
    assert_eq!(handed.said("secret queued"), some("s1"));
}

#[test]
fn an_extension_that_changes_one_of_two_equal_steers_leaves_each_its_own() {
    let mut handed = Handed::default();
    handed.sent("s1", "a");
    handed.sent("s2", "a");
    queue(&mut handed, &["A", "a"]);
    handed.confirm("s1");
    assert!(handed.stands("s1") && handed.stands("s2"));
    assert_eq!(handed.said("A"), some("s1"));
    assert_eq!(handed.said("a"), some("s2"));
}

#[test]
fn review_an_extension_then_a_rewrite_stays_unconfirmed() {
    let mut handed = Handed::default();
    handed.sent("s", "A");
    queue(&mut handed, &["E"]);
    queue(&mut handed, &["E", "A changed"]);
    queue(&mut handed, &["A changed"]);
    assert_eq!(handed.said("E"), None);
    assert!(handed.given_back(&["A changed".into()]).is_empty());
    assert!(handed.gone().is_empty());
    assert_eq!(handed.ambiguous(u64::MAX), ["s"]);
    assert!(handed.rest().is_empty());
}

#[test]
fn look_a_consumed_guess_before_the_response_cannot_claim_a_steer() {
    for second in [false, true] {
        let mut handed = Handed::default();
        handed.sent("s", "A");
        if second {
            handed.sent("s2", "B");
        }
        queue(&mut handed, &["E"]);
        if second {
            queue(&mut handed, &["E", "changed"]);
            queue(&mut handed, &["changed"]);
        } else {
            queue(&mut handed, &[]);
        }
        assert_eq!(handed.said("E"), None);
        if second {
            queue(&mut handed, &["changed", "B"]);
        } else {
            queue(&mut handed, &["changed"]);
        }
        assert!(handed.given_back(&["changed".into()]).is_empty());
        assert_eq!(handed.ambiguous(u64::MAX), ["s"]);
    }
}
