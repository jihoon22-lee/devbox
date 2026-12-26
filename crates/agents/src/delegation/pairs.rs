//! Look at the proposed target and compare the same facts before each use.

use super::{
    PairChoice, PairPlace, Recheck, Rights, settings_hash,
    store::{Seen, SeenFile, StoredPair},
};
use crate::{
    AgentsError, AgentsService,
    chat::trust::{Answers, FolderId, ToOpen, Trust, answer_key, name},
    command_path::{plain_launch, program_of, tool_path},
    error::project_trust_failure,
    profile,
    reserve::program_name,
};
use devbox_harness::{
    adapter::{self, Family, FolderSettings},
    launcher::Launcher,
    model::SettingKey,
    rights::child,
};
use devbox_protocol::Fail;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tokio::time::timeout;

type Inspection = Result<(Rights, Seen), (Recheck, Fail<AgentsError>)>;

/// An assignment-prefixed line runs under bash with the inherited PATH. An explicit
/// PATH on the line wins over that, including when env starts the program.
fn behind_prefix(program: &str, path: Option<&str>, wrapper: Option<&Path>) -> Option<Launcher> {
    if program_of(program)? != program {
        return None;
    }
    if Path::new(program).is_absolute() {
        return Launcher::at(Path::new(program));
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
    Launcher::search(program, &path)
}

/// Only the family's own executable can be judged by its known arguments.
/// A differently named launcher may supply additional grants, even with no arguments.
pub(super) fn own_arguments(family: Family, words: &[String]) -> Option<&[String]> {
    let (program, arguments) = words.split_first()?;
    (Path::new(program).file_name()? == program_name(family).as_str()).then_some(arguments)
}

/// Compute the confirmed identity from the exact lookup the caller will use.
/// A login shell that answered once is never asked again here.
pub(crate) struct ProfileIdentity {
    pub hash: String,
    pub programs: Vec<Launcher>,
    arguments: Option<Vec<String>>,
}

pub(crate) fn profile_identity(
    profile: &profile::ToolProfile,
    home: &Path,
    family: Family,
    direct: Option<&Path>,
) -> Option<ProfileIdentity> {
    let launch = plain_launch(&profile.command, Some(home));
    if profile.acp.is_none() {
        // Keep the PATH evidence only when it reaches the program the
        // conversation parser found. A wrapper such as nice is insufficient.
        let invocation = devbox_harness::profile::invocation(&profile.command, Some(home))?;
        let identified = launch
            .as_ref()
            .map(|line| line.words[0].as_str())
            .or_else(|| program_of(&profile.command))?;
        if identified != invocation.words[0] {
            return None;
        }
    }
    let mut programs = Vec::new();
    let program = match &launch {
        Some(line) if profile.acp.is_none() && (direct.is_none() || !line.envs.is_empty()) => {
            for (env, path) in &line.envs {
                programs.push(behind_prefix(env, path.as_deref(), direct)?);
            }
            behind_prefix(&line.words[0], line.path.as_deref(), direct)?
        }
        None if program_of(&profile.command)
            .is_some_and(|word| word.rsplit('/').next() == Some("env")) =>
        {
            return None;
        }
        _ => {
            let direct = direct?;
            // A shared install directory comes last in the PATH of a shell
            // launch. Keep earlier candidates so setup cannot shadow it.
            if profile.acp.is_none()
                && let Some(word) = program_of(&profile.command)
                && direct.file_name().is_some_and(|name| name == word)
            {
                behind_prefix(word, None, Some(direct))?
            } else {
                Launcher::at(direct)?
            }
        }
    };
    programs.push(program);
    let arguments = launch
        .as_ref()
        .filter(|_| profile.acp.is_none())
        .and_then(|line| own_arguments(family, &line.words))
        .map(<[String]>::to_vec);
    // Bind the command and its assignments into the digest. Only the digest is stored.
    let encoded = serde_json::to_vec(&(
        family,
        direct,
        &programs,
        &profile.command,
        &profile.acp,
        &profile.prompt_arg,
    ))
    .ok()?;
    Some(ProfileIdentity {
        hash: format!("{:x}", Sha256::digest(encoded)),
        programs,
        arguments,
    })
}

fn permission_error() -> Fail<AgentsError> {
    AgentsError::SettingUnknown {
        key: SettingKey::Permission,
    }
    .into()
}

pub(super) async fn identity(folder: &Path) -> Option<String> {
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
    #[cfg(test)]
    pub(crate) async fn look(
        &self,
        choice: &PairChoice,
        trust: Option<&crate::TrustAnswer>,
    ) -> Inspection {
        let mut route = trust.cloned().map(Answers::new);
        self.look_with_worktrees(choice, route.as_mut(), &[]).await
    }

    pub(super) async fn look_with_worktrees(
        &self,
        choice: &PairChoice,
        trust: Option<&mut Answers>,
        worktrees: &[(&str, &str)],
    ) -> Inspection {
        self.inspect_pair(
            &choice.profile,
            &choice.place,
            choice.settings.permission.as_deref(),
            trust,
            None,
            worktrees,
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
            &[],
        )
        .await
        .err()
        .map(|(reason, _)| reason)
    }

    // Compare the same tool key and canonical owner used by the trust store, not display labels.
    async fn shared_worktree_answer(
        &self,
        open: ToOpen<'_>,
        worktrees: &[(&str, &str)],
    ) -> crate::service::Result<bool> {
        let key = answer_key(open.family, open.profile, open.acp)?;
        for &(id, project) in worktrees {
            let Some(profile) = profile::resolve(&self.profiles, id) else {
                continue;
            };
            let Some(family) = profile::chat_family(&profile) else {
                continue;
            };
            if answer_key(family, id, profile.acp.as_deref())? != key {
                continue;
            }
            if let Some(root) = self
                .projects
                .get(project)
                .await
                .map_err(project_trust_failure)?
                && self.checked_folder(&root.path).await? == open.owner
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn inspect_pair(
        &self,
        id: &str,
        place: &PairPlace,
        permission: Option<&str>,
        answer: Option<&mut Answers>,
        stored: Option<&StoredPair>,
        worktrees: &[(&str, &str)],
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
        let until = tokio::time::Instant::now() + self.opening_limit();
        let home = self.paths.home.clone();
        let launch_profile = profile.clone();
        let ProfileIdentity {
            hash, arguments, ..
        } = crate::chat::launch::call_tool(until, move || {
            profile_identity(
                &launch_profile,
                &home,
                family,
                found.as_ref().map(|tool| tool.program.as_path()),
            )
        })
        .await
        .ok()
        .flatten()
        .ok_or_else(|| changed(Profile))?;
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
            location: if base.is_some() {
                crate::TaskLocation::Worktree
            } else {
                crate::TaskLocation::Directory
            },
            family,
            profile: id,
            acp: profile.acp.as_deref(),
            work: &real,
            owner: &real,
            command: &profile.command,
            permission: if stored.is_some() { None } else { permission },
        };
        let mut trust = self.trust_or_ask(open, answer).await.map_err(|e| match e {
            Fail::Domain(AgentsError::InvalidInput) => (Folder, e),
            _ => (Settings, e),
        })?;
        if let Trust::Ask(ask) = &mut trust
            && !ask.worktree
            && !worktrees.is_empty()
        {
            ask.worktree = self
                .shared_worktree_answer(open, worktrees)
                .await
                .map_err(|e| (Settings, e))?;
        }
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
            .and_then(|value| child(family, value, arguments.as_deref()))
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
