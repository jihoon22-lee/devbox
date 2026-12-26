use super::*;
#[test]
fn prompt_starting_with_at_sign_is_prefixed_for_pi_only() {
    let prompts = [
        "@notes.md fix it",
        "@",
        "-x",
        "--",
        "--model=unrequested",
        "quotes '\" $HOME $(touch injected) `touch ticked` \\ end",
        "한국어 --option\n두 번째 줄",
        "",
        " @spaced",
        "see @notes.md",
    ];
    // Claude, Codex and opencode get the prompt byte for byte.
    for hooks in [Hooks::Claude, Hooks::Codex, Hooks::Opencode, Hooks::None] {
        for prompt in prompts {
            assert_eq!(prompt_text(hooks, prompt), prompt, "{hooks:?} {prompt:?}");
        }
    }
    // pi would attach `@…` as a file: one leading space keeps it the message.
    for prompt in prompts {
        let expected = match prompt.strip_prefix('@') {
            Some(_) => format!(" {prompt}"),
            None => prompt.to_owned(),
        };
        assert_eq!(prompt_text(Hooks::Pi, prompt), expected, "{prompt:?}");
    }
}
