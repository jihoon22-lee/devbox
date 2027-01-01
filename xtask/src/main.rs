mod notices;
mod ts;
use anyhow::{Context, Result, bail};
use std::path::Path;

const USAGE: &str = "usage: cargo run -p xtask -- gen-ts [--check] | notices";

#[derive(Debug, PartialEq, Eq)]
enum Command {
    GenTs { check: bool },
    Notices,
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse_args(&args)? {
        Command::GenTs { check } => gen_ts(check),
        Command::Notices => notices::run(),
    }
}

fn gen_ts(check: bool) -> Result<()> {
    let mut exporter = ts::TsExporter::new();
    devbox_protocol::system::export(&mut exporter);
    devbox_protocol::debug::export(&mut exporter);
    devbox_projects::export(&mut exporter);
    devbox_terminal::export(&mut exporter);
    devbox_agents::export(&mut exporter);
    devbox_runtime::export(&mut exporter);
    devbox_workflows::export(&mut exporter);
    devbox_observe::export(&mut exporter);
    devbox_secrets::export(&mut exporter);
    devbox_api::export(&mut exporter);
    devbox_webhooks::export(&mut exporter);
    devbox_tools::export(&mut exporter);
    devbox_core::notify::export(&mut exporter);
    // Request fields refine this shared type with literal TypeScript intersections.
    ts_rs::TypeVisitor::visit::<devbox_agents::ReviewExpect>(&mut exporter);
    // `api.send` 스트림 NDJSON 이벤트.
    ts_rs::TypeVisitor::visit::<devbox_api::SendEvent>(&mut exporter);
    ts_rs::TypeVisitor::visit::<devbox_api::RealtimeEvent>(&mut exporter);
    ts_rs::TypeVisitor::visit::<devbox_api::WsInput>(&mut exporter);
    ts_rs::TypeVisitor::visit::<devbox_api::GrpcEvent>(&mut exporter);
    ts_rs::TypeVisitor::visit::<devbox_api::McpEvent>(&mut exporter);
    ts_rs::TypeVisitor::visit::<devbox_api::McpInput>(&mut exporter);
    devbox_documents::export(&mut exporter);
    devbox_folders::export(&mut exporter);
    devbox_notes::export(&mut exporter);
    devbox_search::export(&mut exporter);
    devbox_activity::export(&mut exporter);
    devbox_deps::export(&mut exporter);
    devbox_lsp::export(&mut exporter);
    devbox_git::rpc::export(&mut exporter);
    // `search.query` stream lines (JSON Lines of this type).
    ts_rs::TypeVisitor::visit::<devbox_search::SearchChunk>(&mut exporter);
    ts_rs::TypeVisitor::visit::<devbox_lsp::RelayMessage>(&mut exporter);
    ts_rs::TypeVisitor::visit::<devbox_lsp::WorkspaceProof>(&mut exporter);
    ts_rs::TypeVisitor::visit::<devbox_lsp::WorkspaceIdentity>(&mut exporter);
    ts_rs::TypeVisitor::visit::<devbox_lsp::WorkspaceValidation>(&mut exporter);
    let out = exporter.render()?;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../app/src/rpc/gen/rpc.ts");
    update_file(&path, &out, check)?;
    println!(
        "gen-ts: {}",
        if check {
            "up to date"
        } else {
            "wrote app/src/rpc/gen/rpc.ts"
        }
    );
    Ok(())
}

fn parse_args(args: &[String]) -> Result<Command> {
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["gen-ts"] => Ok(Command::GenTs { check: false }),
        ["gen-ts", "--check"] => Ok(Command::GenTs { check: true }),
        ["notices"] => Ok(Command::Notices),
        _ => bail!(USAGE),
    }
}

fn update_file(path: &Path, out: &str, check: bool) -> Result<()> {
    if check {
        let current = std::fs::read_to_string(path)
            .with_context(|| format!("cannot check {}; run `pnpm gen`", path.display()))?;
        if current != out {
            bail!(
                "{} 가 선언과 다릅니다. `pnpm gen`을 실행해 커밋하세요.",
                path.display()
            );
        }
    } else {
        std::fs::create_dir_all(path.parent().context("gen dir")?)?;
        std::fs::write(path, out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_the_complete_command_line() {
        let args = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            parse_args(&args(&["gen-ts"])).expect("gen-ts parses"),
            Command::GenTs { check: false }
        );
        assert_eq!(
            parse_args(&args(&["gen-ts", "--check"])).expect("gen-ts check parses"),
            Command::GenTs { check: true }
        );
        assert_eq!(
            parse_args(&args(&["notices"])).expect("notices parses"),
            Command::Notices
        );
        for invalid in [
            vec![],
            vec!["other"],
            vec!["gen-ts", "--unknown"],
            vec!["gen-ts", "--check", "--check"],
            vec!["notices", "--check"],
            vec!["notices", "notices"],
        ] {
            assert_eq!(
                parse_args(&args(&invalid))
                    .expect_err("invalid arguments are rejected")
                    .to_string(),
                USAGE
            );
        }
    }

    #[test]
    fn generation_creates_directories_and_check_never_writes() {
        let dir = tempfile::tempdir().expect("create fixture directory");
        let path = dir.path().join("nested/rpc.ts");
        assert!(update_file(&path, "contract\n", true).is_err());
        assert!(!path.exists());
        update_file(&path, "contract\n", false).expect("update or verify fixture content");
        update_file(&path, "contract\n", true).expect("update or verify fixture content");
        assert!(update_file(&path, "changed\n", true).is_err());
        assert_eq!(
            std::fs::read_to_string(&path).expect("read generated fixture"),
            "contract\n"
        );
        update_file(&path, "changed\n", false).expect("update or verify fixture content");
        update_file(&path, "changed\n", true).expect("update or verify fixture content");
    }
}
