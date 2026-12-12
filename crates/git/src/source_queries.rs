use crate::{GitError, model::*, run::git};
use serde::{Deserialize, Serialize};
use std::path::Path;
#[derive(Debug, Clone, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct SourceFile {
    pub path: String,
    pub old_path: Option<String>,
    pub index_status: String,
    pub worktree_status: String,
    pub conflicted: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct SourceStatus {
    pub expect: SourceExpect,
    pub summary: crate::StatusSummary,
    pub files: Vec<SourceFile>,
    pub warnings: Vec<crate::safety::GitConfigWarning>,
}
#[derive(Debug, Clone, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct SourceBranch {
    pub name: String,
    pub oid: String,
    pub current: bool,
    pub remote: bool,
    pub upstream: Option<String>,
}
/// A read-only display poll needs neither file contents nor the guards used by mutations.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct SourceOverview {
    pub branch: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub changed: u32,
    pub conflicted: bool,
}
pub async fn overview(dir: &Path) -> Result<SourceOverview, GitError> {
    let mut result = SourceOverview::default();
    let mut rename_origin = false;
    crate::run::git_nul_records::<(), _>(
        dir,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "--untracked-files=all",
            "-z",
        ],
        |entry| {
            if rename_origin {
                // A type-2 entry consumes another record, even if the old path looks like a header.
                rename_origin = false;
            } else if entry.starts_with(b"# ") {
                let header = std::str::from_utf8(entry).map_err(|_| GitError::InvalidEncoding)?;
                let summary = crate::status::parse_status(header)?;
                if entry.starts_with(b"# branch.head ") {
                    result.branch = summary.branch;
                } else if entry.starts_with(b"# branch.ab ") {
                    result.ahead = summary.ahead;
                    result.behind = summary.behind;
                }
            } else if let [kind @ (b'1' | b'2' | b'u' | b'?'), b' ', ..] = entry {
                result.changed = result
                    .changed
                    .checked_add(1)
                    .ok_or(GitError::LimitExceeded)?;
                result.conflicted |= *kind == b'u';
                rename_origin = *kind == b'2';
            } else if !entry.starts_with(b"! ") {
                return Err(GitError::InvalidOutput);
            }
            Ok(std::ops::ControlFlow::Continue(()))
        },
    )
    .await?;
    if rename_origin {
        return Err(GitError::InvalidOutput);
    }
    Ok(result)
}
pub async fn status(dir: &Path) -> Result<SourceStatus, GitError> {
    let expect = crate::branches::expect(dir).await?;
    let (out, warnings) = tokio::try_join!(
        git(
            dir,
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "--untracked-files=all",
                "-z",
            ],
        ),
        crate::safety::warnings(dir),
    )?;
    let summary = crate::status::parse_status(&out)?;
    let mut records = out.split_terminator('\0');
    let mut files = Vec::new();
    while let Some(record) = records.next() {
        if record.starts_with("# ") || record.starts_with("! ") {
            continue;
        }
        let count = match record.as_bytes().first() {
            Some(b'1') => 9,
            Some(b'2') => 10,
            Some(b'u') => 11,
            Some(b'?') => {
                files.push(SourceFile {
                    path: record[2..].into(),
                    old_path: None,
                    index_status: "?".into(),
                    worktree_status: "?".into(),
                    conflicted: false,
                });
                continue;
            }
            _ => return Err(GitError::InvalidOutput),
        };
        let fields = record.splitn(count, ' ').collect::<Vec<_>>();
        if fields.len() != count || fields[1].len() != 2 {
            return Err(GitError::InvalidOutput);
        }
        let old_path = if count == 10 {
            Some(records.next().ok_or(GitError::InvalidOutput)?.into())
        } else {
            None
        };
        files.push(SourceFile {
            path: fields[count - 1].into(),
            old_path,
            index_status: fields[1][0..1].into(),
            worktree_status: fields[1][1..2].into(),
            conflicted: count == 11,
        });
    }
    if crate::branches::expect(dir).await? != expect {
        return Err(GitError::StateChanged);
    }
    Ok(SourceStatus {
        expect,
        summary,
        files,
        warnings,
    })
}
pub async fn branches(dir: &Path) -> Result<Vec<SourceBranch>, GitError> {
    let out = git(
        dir,
        &[
            "for-each-ref",
            "--format=%(refname)%00%(objectname)%00%(HEAD)%00%(upstream)%00",
            "refs/heads/",
            "refs/remotes/",
        ],
    )
    .await?;
    let mut fields = out.split_terminator('\0');
    let mut result = Vec::new();
    while let Some(name) = fields.next() {
        let name = name.trim_start_matches('\n');
        if name.is_empty() {
            continue;
        }
        let oid = fields.next().ok_or(GitError::InvalidOutput)?;
        let current = fields.next().ok_or(GitError::InvalidOutput)? == "*";
        let upstream = fields.next().ok_or(GitError::InvalidOutput)?;
        let remote = name.starts_with("refs/remotes/");
        result.push(SourceBranch {
            name: name
                .strip_prefix(if remote {
                    "refs/remotes/"
                } else {
                    "refs/heads/"
                })
                .ok_or(GitError::InvalidOutput)?
                .into(),
            oid: oid.into(),
            current,
            remote,
            upstream: (!upstream.is_empty()).then(|| upstream.into()),
        });
    }
    Ok(result)
}
