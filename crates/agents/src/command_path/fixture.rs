use super::{Arc, BoxFuture, Path, PathBuf, ShellAnswer, ShellProbe};

/// Unit tests answer every lookup with an owned executable; they never run the user's shell.
pub(crate) fn fixture_shell(home: &Path) -> Arc<dyn ShellProbe> {
    struct Fixed(PathBuf);
    impl ShellProbe for Fixed {
        fn command_v<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ShellAnswer> {
            Box::pin(async move { ShellAnswer::Answered(Some(self.0.clone())) })
        }
    }
    let dir = home.join("fixture-bin");
    std::fs::create_dir_all(&dir).expect("owned fixture folder");
    let tool = dir.join("agent-cli");
    // A lookup must never start it: running it leaves `agent-cli.invoked` behind.
    let script = "#!/bin/sh\n: > \"$0.invoked\"\n";
    #[cfg(unix)]
    devbox_test_support::write_executable(&tool, script);
    #[cfg(not(unix))]
    std::fs::write(&tool, script).expect("owned fixture tool");
    Arc::new(Fixed(tool))
}
