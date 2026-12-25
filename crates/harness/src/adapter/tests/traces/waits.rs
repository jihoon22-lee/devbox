use super::*;

#[test]
fn a_tool_waits_once_and_only_before_it_is_open() {
    let started = || (Input::Started, Step::default());
    let waits = || line(vec![Event::OpenWaits]);
    let failed = || line(vec![Event::OpenFailed(OpenFailure::InUse)]);
    assert_eq!(check_contract(&[started(), waits(), failed()]), Ok(()));
    for trace in [
        vec![started(), waits(), waits()],
        vec![started(), failed(), waits()],
        after_open(vec![waits()]),
    ] {
        let rule = "OpenWaits comes at most once, before Opened or OpenFailed";
        assert_eq!(check_contract(&trace), Err(Broken { step: 2, rule }));
    }
}
