//! Look at the proposed target and compare the same facts before each use.

use super::{
    PairChoice, PairPlace, Recheck, Rights, settings_hash,
    store::{Seen, SeenFile, StoredPair},
};
use crate::{
    AgentsError, AgentsService, TrustAnswer,
    chat::trust::{FolderId, ToOpen, Trust, name},
    command_path::{executable, plain_launch, program_of, search_path, tool_path},
    error::project_trust_failure,
    profile,
    reserve::program_name,
};
use devbox_harness::{
    adapter::{self, Family, FolderSettings},
    model::SettingKey,
    rights::child,
};
use devbox_protocol::{Fail, Internal};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tokio::time::timeout;

type Inspection = Result<(Rights, Seen), (Recheck, Fail<AgentsError>)>;

/// An assignment-prefixed line runs under bash with the inherited PATH. An explicit
/// PATH on the line wins over that, including when env starts the program.
fn behind_prefix(program: &str, path: Option<&str>, wrapper: Option<&Path>) -> Option<PathBuf> {
    if program_of(program)? != program {
        return None;
    }
    if Path::new(program).is_absolute() {
        return Some(program.into());
    }
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let path = match (path, wrapper) {
        (Some(value), _) => value.into(),
        (None, Some(wrapper)) => tool_path(wrapper, &inherited),
        (None, None) => inherited,
    };
    // A relative or empty entry can select a different program in each new worktree.
    if std::env::split_paths(&path).any(|entry| !entry.is_absolute()) {
        return None;
    }
    search_path(program, &path)
}

/// Only the family's own executable can be judged by its known arguments.
/// A differently named launcher may supply additional grants, even with no arguments.
fn own_arguments(family: Family, words: &[String]) -> Option<&[String]> {
    let (program, arguments) = words.split_first()?;
    (Path::new(program).file_name()? == program_name(family).as_str()).then_some(arguments)
}

fn permission_error() -> Fail<AgentsError> {
    AgentsError::SettingUnknown {
        key: SettingKey::Permission,
    }
    .into()
}

async fn identity(folder: &Path) -> Option<String> {
    let path = folder.to_owned();
    tokio::task::spawn_blocking(move || FolderId::of(&path).ok().map(|id| id.to_string()))
        .await
        .ok()?
}

async fn contents(
    folder: &Path,
    base: Option<&str>,
    settings: FolderSettings,
    shown: Vec<PathBuf>,
) -> Option<Vec<SeenFile>> {
    if settings != FolderSettings::Use {
        return Some(Vec::new());
    }
    let files = shown
        .into_iter()
        .map(|path| Some((name(&path, folder, folder)?, path)))
        .collect::<Option<Vec<_>>>()?;
    match base {
        Some(branch) => settings_hash::at_branch(folder, branch, &files).await,
        None => tokio::task::spawn_blocking(move || settings_hash::of_folder(&files))
            .await
            .ok()?,
    }
}

impl AgentsService {
    pub(crate) async fn look(
        &self,
        choice: &PairChoice,
        trust: Option<&TrustAnswer>,
    ) -> Inspection {
        self.inspect_pair(
            &choice.profile,
            &choice.place,
            choice.settings.permission.as_deref(),
            trust,
            None,
        )
        .await
    }

    pub(crate) async fn recheck(&self, stored: &StoredPair) -> Option<Recheck> {
        let pair = &stored.pair;
        self.inspect_pair(
            &pair.profile,
            &pair.place,
            pair.settings.permission.as_deref(),
            None,
            Some(stored),
        )
        .await
        .err()
        .map(|(reason, _)| reason)
    }

    async fn inspect_pair(
        &self,
        id: &str,
        place: &PairPlace,
        permission: Option<&str>,
        answer: Option<&TrustAnswer>,
        stored: Option<&StoredPair>,
    ) -> Inspection {
        use Recheck::*;
        let before = stored.map(|stored| &stored.seen);
        let changed = |reason| (reason, AgentsError::InvalidInput.into());
        let profile = profile::resolve(&self.profiles, id).ok_or_else(|| {
            (
                Profile,
                AgentsError::ProfileNotFound { id: id.into() }.into(),
            )
        })?;
        let family = profile::chat_family(&profile).ok_or_else(|| {
            (
                Profile,
                AgentsError::ChatUnsupported {
                    tool: profile.label.clone(),
                }
                .into(),
            )
        })?;
        let found = self
            .resolve_chat_tool(&profile)
            .await
            .map_err(|e| (Profile, e))?;
        let launch = plain_launch(&profile.command, Some(&self.paths.home));
        let direct = found.as_ref().map(|tool| tool.program.as_path());
        let mut wrappers = Vec::new();
        let program = match &launch {
            Some(line) if profile.acp.is_none() && (direct.is_none() || !line.envs.is_empty()) => {
                for (env, path) in &line.envs {
                    let wrapper = behind_prefix(env, path.as_deref(), direct)
                        .filter(|path| executable(path).unwrap_or(false))
                        .ok_or_else(|| changed(Profile))?;
                    wrappers.push(
                        tokio::fs::canonicalize(wrapper)
                            .await
                            .map_err(|_| changed(Profile))?,
                    );
                }
                behind_prefix(&line.words[0], line.path.as_deref(), direct)
            }
            // With uncertain env syntax a lookup found only the wrapper.
            None if program_of(&profile.command)
                .is_some_and(|word| word.rsplit('/').next() == Some("env")) =>
            {
                None
            }
            _ => direct.map(Path::to_owned),
        }
        .filter(|path| executable(path).unwrap_or(false))
        .ok_or_else(|| changed(Profile))?;
        let real_program = tokio::fs::canonicalize(&program)
            .await
            .map_err(|_| changed(Profile))?;
        let arguments = launch
            .as_ref()
            .filter(|_| profile.acp.is_none())
            .and_then(|line| own_arguments(family, &line.words));
        // The command includes environment assignments. Neither it nor the ACP arguments
        // belong in a row. A label or a new version of the same tool changes nothing.
        let encoded = serde_json::to_vec(&(
            family,
            direct,
            wrappers,
            program,
            real_program,
            &profile.command,
            &profile.acp,
            &profile.prompt_arg,
        ))
        .internal("encode the confirmed profile")
        .map_err(|e| (Profile, e))?;
        let hash = format!("{:x}", Sha256::digest(encoded));
        if before.is_some_and(|old| old.profile != hash) {
            return Err(changed(Profile));
        }

        let path = match place {
            PairPlace::Folder { path } => path.clone(),
            PairPlace::Project { project_id, .. } => {
                self.projects
                    .get(project_id)
                    .await
                    .map_err(|e| (Project, project_trust_failure(e)))?
                    .ok_or_else(|| {
                        (
                            Project,
                            AgentsError::ProjectNotFound {
                                id: project_id.clone(),
                            }
                            .into(),
                        )
                    })?
                    .path
            }
        };
        let real = self.checked_folder(&path).await.map_err(|e| (Folder, e))?;
        let folder = real.to_str().ok_or_else(|| changed(Folder))?;
        let folder_id = timeout(self.opening_limit(), identity(&real))
            .await
            .ok()
            .flatten()
            .ok_or_else(|| changed(Folder))?;
        if before.is_some_and(|old| old.folder != folder || old.folder_id != folder_id) {
            return Err(changed(Folder));
        }
        let base = match place {
            PairPlace::Folder { .. } => None,
            PairPlace::Project {
                project_id,
                base_branch,
            } => {
                let snapshot = self
                    .projects
                    .setup_snapshot(project_id)
                    .await
                    .map_err(|e| (Project, project_trust_failure(e)))?;
                if snapshot.canonical_path() != folder {
                    return Err(changed(Project));
                }
                let commit = devbox_git::checked_out::branch_commit(&real, base_branch)
                    .await
                    .map_err(|_| changed(Project))?;
                Some(commit)
            }
        };

        // Recheck settings before permission, even when the new files hide that permission.
        let open = ToOpen {
            family,
            profile: id,
            acp: profile.acp.as_deref(),
            work: &real,
            owner: &real,
            command: &profile.command,
            permission: if stored.is_some() { None } else { permission },
        };
        let trust = self
            .trust_or_ask(open, answer)
            .await
            .map_err(|e| (Settings, e))?;
        if matches!(trust, Trust::NotKept) {
            return Err((Permission, permission_error()));
        }
        let (used, _) = trust.used().map_err(|e| (Settings, e.into()))?;
        let settings = used.settings;
        if before.is_some_and(|old| old.settings != settings) {
            return Err(changed(Settings));
        }
        let offered = adapter::tool(family).permissions(settings, &used.shown, &profile.command);
        let read = contents(&real, base.as_deref(), settings, used.shown);
        let files = timeout(self.opening_limit(), read)
            .await
            .ok()
            .flatten()
            .ok_or_else(|| changed(Settings))?;
        if before.is_some_and(|old| old.files != files) {
            return Err(changed(Settings));
        }

        let step = permission
            .filter(|value| offered.iter().any(|choice| choice.value == *value))
            .and_then(|value| child(family, value, arguments))
            .ok_or_else(|| (Permission, permission_error()))?;
        if stored.is_some_and(|old| old.unknown() || old.pair.step != step || old.pair.cap < step) {
            return Err((Permission, permission_error()));
        }
        Ok((
            step,
            Seen {
                profile: hash,
                folder: folder.into(),
                folder_id,
                settings,
                files,
            },
        ))
    }
}
