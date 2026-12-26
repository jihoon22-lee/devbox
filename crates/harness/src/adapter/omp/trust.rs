//! What omp runs by itself as it opens in a folder. It never asks whether a folder is trusted, so
//! Devbox does, and a file missed here is a program that runs unasked. Only what is run is looked
//! for: omp reads the text of a folder in a terminal too.

use crate::adapter::checkout::{Seen, seen, through_proc};
use crate::adapter::rpc::{
    folder::{found, uncertain},
    overrides,
};
use crate::adapter::{Family, Place, TrustFiles};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The two files omp reads whatever it is told. A conversation cannot be opened without them.
pub const SETTINGS: [&str; 2] = [".omp/config.yml", ".omp/settings.json"];
const COMMANDS: &str = ".omp/commands";
/// In the work folder alone, besides [`SETTINGS`]: what is run, MCP servers, language servers.
const EACH: [&str; 29] = [
    ".omp/extensions",
    ".omp/hooks/pre",
    ".omp/hooks/post",
    ".omp/tools",
    COMMANDS,
    ".omp/mcp.json",
    ".omp/plugin-overrides.json",
    ".omp/.mcp.json",
    "mcp.json",
    ".mcp.json",
    ".claude/mcp.json",
    ".claude/.mcp.json",
    ".codex/config.toml",
    "opencode.json",
    "opencode.jsonc",
    ".opencode/opencode.json",
    ".opencode/opencode.jsonc",
    "lsp.json",
    "lsp.yaml",
    "lsp.yml",
    ".lsp.json",
    ".lsp.yaml",
    ".lsp.yml",
    ".omp/lsp.json",
    ".omp/lsp.yaml",
    ".omp/lsp.yml",
    ".omp/.lsp.json",
    ".omp/.lsp.yaml",
    ".omp/.lsp.yml",
];
/// Extensions, which omp also loads from a folder above, past the top of a repository.
const PLUGINS: [&str; 4] = [
    ".omp/plugins/installed_plugins.json",
    ".omp/plugins/omp-plugins.lock.json",
    ".omp/plugins/package.json",
    ".omp/plugins/node_modules",
];

/// What only omp does with either answer, and with the only one.
const BOTH: &str = "omp는 설정 없이 열면 내가 만든 확장, 스킬, 규칙, MCP 서버도 쓰지 않고, 설정을 쓰면 폴더에 있는 언어 서버도 실행합니다.";
const SERVERS: &str = "omp는 폴더에 있는 언어 서버도 실행합니다.";

pub fn files(place: &Place<'_>) -> io::Result<TrustFiles> {
    let folder = place.folder;
    let settings = found(folder, &SETTINGS, &[])?;
    let no_settings = settings.is_empty();
    let mut all: BTreeSet<PathBuf> = settings.into_iter().collect();
    let commands = folder.join(COMMANDS);
    for path in found(folder, &EACH, &[])? {
        if !is_text(&commands, &path)? {
            all.insert(path);
        }
    }
    let own = fs::canonicalize(place.home.join(".omp/plugins")).ok();
    for above in folder.ancestors() {
        if !is_users(&above.join(".omp/plugins"), own.as_deref())? {
            all.extend(found(above, &PLUGINS, &[])?);
        }
    }
    // Variables that load extensions and end approvals. Alone it asks nothing: such a
    // conversation is started in an empty folder, where omp does not read it.
    let redirected = overrides::inventory(Family::Omp, place, &mut all)?;
    let selectable = super::launch::selectable(place.command);
    let without = no_settings && selectable && !redirected;
    let dotenv = folder.join(".env");
    if !all.is_empty() && found(folder, &[".env"], &[])?.contains(&dotenv) {
        all.insert(dotenv);
    }
    let note = match (all.is_empty(), without) {
        (true, _) => None,
        (false, _) if redirected || !selectable => Some(
            "프로필의 명령이나 환경 변수 때문에 폴더 설정을 빼고 열 수 없습니다. 폴더에 있는 언어 서버도 실행합니다.",
        ),
        (false, true) => Some(BOTH),
        (false, false) => Some(SERVERS),
    };
    Ok(TrustFiles {
        unresolved: Vec::new(),
        ask_each_time: uncertain(&all).unwrap_or(true),
        files: all.into_iter().collect(),
        asks: false,
        without,
        note: note.map(Into::into),
    })
}

/// A command in Markdown is text to omp. Only a file that is surely one.
fn is_text(commands: &Path, path: &Path) -> io::Result<bool> {
    let named = path.parent() == Some(commands)
        && path
            .file_name()
            .is_some_and(|name| name.as_encoded_bytes().ends_with(b".md"));
    Ok(named && seen(path)? == Seen::There && !fs::metadata(path)?.is_dir())
}

/// The user's own plugins. Through `/proc` the daemon's way there does not tell omp's.
fn is_users(plugins: &Path, own: Option<&Path>) -> io::Result<bool> {
    let Some(own) = own else {
        return Ok(false);
    };
    Ok(!through_proc(plugins)? && fs::canonicalize(plugins).is_ok_and(|real| real == own))
}
