use super::version_token;

#[test]
fn a_version_is_read_wherever_a_tool_puts_it() {
    for (said, version) in [
        ("1.2.3", Some("1.2.3")),
        ("codex-cli 0.180.0\n", Some("0.180.0")),
        ("opencode v1.19.4", Some("1.19.4")),
        ("2.1.357 (Claude Code)", Some("2.1.357")),
        // Behind the name and a slash, as omp says it.
        ("omp/19.8.0", Some("19.8.0")),
        ("omp/19.4.2 linux-x64 node-v24.1.0", Some("19.4.2")),
        ("name/1.2.3", Some("1.2.3")),
        ("my-tool_x.y/v1.10.0-beta.1", Some("1.10.0")),
        // The first one counts, also when it stands behind a slash.
        ("omp/19.8.0 (bun 1.3.1)", Some("19.8.0")),
        // A folder is not a name.
        ("/1.2.3", None),
        ("./1.2.3", None),
        ("/opt/node/24.1.0", None),
        ("node24/1.2.3", None),
        ("omp/", None),
        ("omp/19", None),
        ("omp/x/1.2.3", None),
        ("no version here", None),
    ] {
        assert_eq!(version_token(said).as_deref(), version, "{said}");
    }
}
