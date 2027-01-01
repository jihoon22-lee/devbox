//! A bounded, isolated symbol comparison of one daemon-owned working copy.
mod client;
mod symbols;
#[cfg(test)]
mod tests;

use crate::{Language, LspService, process::Process, uri};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use ts_rs::TS;

/// The app cannot specify a root, text, language command, or server options.
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SemanticQuery {
    pub id: String,
    pub path: String,
    pub expect: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SemanticReason {
    MissingServer,
    Unsupported,
    Untrusted,
    Unavailable,
    Changed,
    OutsideProject,
    Limited,
    TimedOut,
    InvalidResponse,
    Busy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SemanticChangeKind {
    Added,
    Removed,
    Changed,
    Moved,
    Renamed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SemanticLocation {
    pub path: String,
    /// One-based line within this precise working copy.
    pub line: u32,
    /// SHA-256 of the UTF-8 text delivered by folders.read, computed by the daemon.
    pub digest: String,
    #[serde(skip)]
    #[ts(skip)]
    columns: Option<(u32, u32)>,
}

impl SemanticLocation {
    fn confirms(&self, text: &str, name: &str) -> bool {
        let Some((start, end)) = self.columns else {
            return false;
        };
        let Some(line) = self
            .line
            .checked_sub(1)
            .and_then(|n| text.lines().nth(n as usize))
        else {
            return false;
        };
        let (Ok(a), Ok(b)) = (
            symbols::offset(line, start as usize),
            symbols::offset(line, end as usize),
        ) else {
            return false;
        };
        line.get(a..b) == Some(name)
    }
}

/// One authority read and one digest per distinct target, even for repeated references.
pub struct VerifiedText {
    text: String,
    digest: String,
}

impl VerifiedText {
    pub fn new(text: String) -> Self {
        Self {
            digest: Self::checksum(&text),
            text,
        }
    }
    pub fn checksum(text: &str) -> String {
        format!("{:x}", Sha256::digest(text.as_bytes()))
    }
    pub fn bind(&self, place: &mut SemanticLocation, name: &str) -> bool {
        place.digest.clear();
        if !place.confirms(&self.text, name) {
            return false;
        }
        place.digest.clone_from(&self.digest);
        true
    }
}

#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SemanticChange {
    pub kind: u32,
    pub name: String,
    pub before_name: Option<String>,
    pub container: String,
    pub before_container: Option<String>,
    pub change: SemanticChangeKind,
    pub old_line: Option<u32>,
    pub line: Option<u32>,
    pub definitions: Vec<SemanticLocation>,
    pub references: Vec<SemanticLocation>,
    #[serde(skip)]
    #[ts(skip)]
    column: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SemanticReport {
    pub id: String,
    pub path: String,
    pub project_id: Option<String>,
    pub work_path: Option<String>,
    pub work_digest: Option<String>,
    pub base: Option<String>,
    pub base_path: Option<String>,
    pub reason: Option<SemanticReason>,
    pub symbols: Vec<SemanticChange>,
    pub definition: bool,
    pub references: bool,
    pub limited: bool,
}

impl SemanticReport {
    pub fn unavailable(query: &SemanticQuery, reason: SemanticReason) -> Self {
        Self {
            id: query.id.clone(),
            path: query.path.clone(),
            project_id: None,
            work_path: None,
            work_digest: None,
            base: None,
            base_path: None,
            reason: Some(reason),
            symbols: vec![],
            definition: false,
            references: false,
            limited: false,
        }
    }
}

/// Prepared by the daemon after ownership, path and project approval checks.
pub struct SemanticInput {
    pub root: PathBuf,
    pub project_id: String,
    pub path: String,
    pub base_path: String,
    pub before: Option<String>,
    pub current: Option<String>,
    pub base: String,
    pub from_path: Option<String>,
}

type Result<T> = std::result::Result<T, SemanticReason>;
pub(super) const MAX_TEXT: usize = 512 * 1024;
const MAX_CHANGES: usize = 64;

pub fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 1024
        && path.as_bytes().get(1) != Some(&b':')
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && devbox_documents::has_only_visible_components(path)
}

/// A Git-only name may be opened in memory only if no live file or linked ancestor occupies it.
pub async fn vacant(root: &Path, path: &str) -> bool {
    if !root.is_absolute() || !valid_path(path) {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2};
        let root = root.to_owned();
        let path = path.to_owned();
        tokio::task::spawn_blocking(move || {
            let flags = OFlags::PATH | OFlags::CLOEXEC;
            let guard = ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS;
            let Ok(dir) = openat2(
                CWD,
                root.as_path(),
                flags | OFlags::DIRECTORY,
                Mode::empty(),
                guard,
            ) else {
                return false;
            };
            let below = guard | ResolveFlags::BENEATH | ResolveFlags::NO_XDEV;
            matches!(
                openat2(&dir, path.as_str(), flags, Mode::empty(), below),
                Err(rustix::io::Errno::NOENT)
            )
        })
        .await
        .unwrap_or(false)
    }
    #[cfg(not(target_os = "linux"))]
    false
}

fn language(path: &str) -> Option<(Language, &'static str)> {
    Some(match Path::new(path).extension()?.to_str()? {
        "rs" => (Language::Rust, "rust"),
        "ts" | "mts" | "cts" => (Language::TypeScript, "typescript"),
        "tsx" => (Language::TypeScript, "typescriptreact"),
        "js" | "mjs" | "cjs" => (Language::TypeScript, "javascript"),
        "jsx" => (Language::TypeScript, "javascriptreact"),
        "py" | "pyi" => (Language::Python, "python"),
        "go" => (Language::Go, "go"),
        "sh" | "bash" => (Language::Bash, "shellscript"),
        "yaml" | "yml" => (Language::Yaml, "yaml"),
        "toml" => (Language::Toml, "toml"),
        "json" => (Language::Json, "json"),
        _ => return None,
    })
}

impl LspService {
    /// The editor actor and its document/diagnostic leases are never attached here.
    pub async fn semantic(&self, query: &SemanticQuery, input: SemanticInput) -> SemanticReport {
        self.analyze(query, input)
            .await
            .unwrap_or_else(|e| SemanticReport::unavailable(query, e))
    }

    async fn analyze(&self, query: &SemanticQuery, input: SemanticInput) -> Result<SemanticReport> {
        use SemanticReason::*;
        let previous = input.from_path.as_deref().unwrap_or(&input.path);
        if !valid_path(&query.path)
            || !valid_path(&input.path)
            || !valid_path(previous)
            || input.base.is_empty()
        {
            return Err(OutsideProject);
        }
        if input.before.is_none() && input.current.is_none() {
            return Err(Unavailable);
        }
        if [&input.before, &input.current]
            .into_iter()
            .flatten()
            .any(|t| t.len() > MAX_TEXT || t.contains('\0'))
        {
            return Err(Limited);
        }
        let (language_id, syntax) = language(&input.path).ok_or(Unsupported)?;
        if language(previous) != Some((language_id, syntax)) {
            return Err(Unsupported);
        }
        let root = tokio::fs::canonicalize(&input.root)
            .await
            .map_err(|_| OutsideProject)?;
        if root != input.root || !root.is_dir() || uri::file_uri(&root).is_none() {
            return Err(OutsideProject);
        }
        let (spec, path, stop) = self.semantic_engine(language_id).ok_or(MissingServer)?;
        if stop.is_cancelled() {
            return Err(Unavailable);
        }
        let mut process = Process::isolated(&path, &spec, &root).map_err(|_| Unavailable)?;
        let result = tokio::select! {
            _=stop.cancelled()=>Err(Unavailable),
            output=tokio::time::timeout(Duration::from_secs(8),
                client::compare(&mut process,query,&input,language_id,syntax))=>output.unwrap_or(Err(TimedOut)),
        };
        process.stop().await;
        result
    }
}
