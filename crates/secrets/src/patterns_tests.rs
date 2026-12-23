use super::*;
use crate::redact::MASK;

#[derive(serde::Deserialize)]
struct TokenCase {
    label: String,
    text: String,
    sensitive: bool,
}

#[test]
fn the_shared_token_cases_are_found_and_masked() {
    let cases: Vec<TokenCase> = serde_json::from_str(include_str!(
        "../../api/tests/fixtures/raw-storage-token-cases.json"
    ))
    .expect("shared cases");
    for TokenCase {
        label,
        text,
        sensitive,
    } in cases
    {
        assert_eq!(contains_known_token(&text), sensitive, "{label}");
        let masked = mask_known_tokens(&text);
        if !sensitive {
            assert_eq!(masked, text, "{label}");
            continue;
        }
        assert!(masked.contains(MASK), "{label}: {masked}");
        assert!(!contains_known_token(&masked), "{label}: {masked}");
        // No long run of the token alphabet survives from the original value.
        let alphabet = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
        for run in text.split(|c| !alphabet(c)).filter(|run| run.len() >= 12) {
            assert!(!masked.contains(run), "{label}: {masked}");
        }
    }
}

#[test]
fn two_tokens_side_by_side_are_both_masked() {
    let first = "aaaaaaaaaa.bbbbbbbbbb.cccccccccc";
    let second = "dddddddddd.eeeeeeeeee.ffffffffff";
    for between in [" ", "\n", ";"] {
        assert_eq!(
            mask_known_tokens(&format!("{first}{between}{second}")),
            format!("{MASK}{between}{MASK}")
        );
    }
}

#[test]
fn a_private_key_header_hides_the_whole_text_and_a_reference_stays() {
    let header = "-----BEGIN RSA PRIVATE KEY-----";
    // Also right behind a token whose alphabet would take the header's dashes.
    for text in [
        format!("deploy with\n{header}\nabc"),
        format!("ghp_abcdefghijklmnop{header}"),
    ] {
        assert!(contains_known_token(&text));
        assert_eq!(mask_known_tokens(&text), MASK);
    }
    assert_eq!(
        mask_known_tokens("use {{secret:sk_abcdefghijklmnop}} or sk_abcdefghijklmnop"),
        format!("use {{{{secret:sk_abcdefghijklmnop}}}} or {MASK}")
    );
}
