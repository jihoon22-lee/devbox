//! The user's settings as `config/read` tells them, and the rights and trust a thread is asked
//! for.

use super::open::{CHOICES, UNREADABLE};
use super::wire::{self, Approval, LayerConfig};
use crate::adapter::{FolderSettings, Open, OpenFailure};
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The writable folders and network of the user's `sandbox_workspace_write`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Workspace {
    pub(super) writable_roots: Vec<String>,
    pub(super) network_access: bool,
    pub(super) exclude_tmpdir_env_var: bool,
    pub(super) exclude_slash_tmp: bool,
}

/// What `config/read` says that counts.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Settings {
    // From the user's own layers: a folder never widens the rights.
    pub(super) approval: Option<Approval>,
    pub(super) reviewer: Option<String>,
    pub(super) sandbox: Option<String>,
    pub(super) profile: Option<String>,
    pub(super) workspace: Workspace,
    // From the user's layers and those of trusted folders.
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    /// A trusted folder or a layer of an unknown kind defines permission profiles.
    pub(super) other_profiles: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub(super) enum Access {
    Mode(String),
    Profile(String),
}

/// Matches no reply.
impl Default for Access {
    fn default() -> Self {
        Self::Mode(String::new())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Rights {
    pub(super) approval: Approval,
    pub(super) reviewer: String,
    pub(super) access: Access,
}

impl Rights {
    pub(super) fn same(&self, other: &Self) -> bool {
        self.approval.same(&other.approval)
            && self.reviewer == other.reviewer
            && self.access == other.access
    }
}

/// The kinds of layer this adapter knows, as `config/read` names them.
const KNOWN_LAYERS: [&str; 9] = [
    "packagedDefaults",
    "mdm",
    "system",
    "enterpriseManaged",
    "user",
    "project",
    "sessionFlags",
    "legacyManagedConfigTomlFromFile",
    "legacyManagedConfigTomlFromMdm",
];
/// The keys that decide what a thread may do.
const RIGHTS_KEYS: [&str; 5] = [
    "approval_policy",
    "approvals_reviewer",
    "sandbox_mode",
    "default_permissions",
    "sandbox_workspace_write",
];

/// Such a profile can give the user's profile other rights under the same name.
fn defines_profiles(config: &LayerConfig) -> bool {
    config
        .permissions
        .as_ref()
        .is_some_and(|map| !map.is_empty())
}

/// Like any reply that cannot be read.
fn refused_reply() -> OpenFailure {
    OpenFailure::Tool {
        message: UNREADABLE.into(),
    }
}

/// The folders that are sent as trusted: those with a file the user was shown.
fn trusted(open: &Open) -> BTreeSet<&Path> {
    if open.trust != FolderSettings::Use {
        return BTreeSet::new();
    }
    open.folder
        .ancestors()
        .filter(|folder| {
            let codex = folder.join(".codex");
            open.shown.iter().any(|file| file.starts_with(&codex))
        })
        .collect()
}

/// A level for every folder above, so that a trust the user gave earlier higher up never counts.
/// `None` when the folder cannot be written down.
pub(super) fn projects(open: &Open) -> Option<Map<String, Value>> {
    let trusted = trusted(open);
    open.folder
        .ancestors()
        .map(|folder| {
            let level = if trusted.contains(folder) {
                "trusted"
            } else {
                "untrusted"
            };
            Some((folder.to_str()?.to_owned(), json!({"trust_level": level})))
        })
        .collect()
}

pub(super) fn settings(layers: &[wire::Layer], open: &Open) -> Result<Settings, OpenFailure> {
    let unreadable = || OpenFailure::Tool {
        message: "Codex의 설정 답을 읽지 못했습니다.".into(),
    };
    let trusted = trusted(open);
    let mut out = Settings::default();
    let mut workspace: [Option<bool>; 3] = [None; 3];
    let mut roots = None;
    let mut unshown = Vec::new();
    for layer in layers {
        let kind = layer.name.kind.as_str();
        let project = kind == "project";
        let codex = layer.name.dot_codex_folder.as_deref().map(Path::new);
        if project && codex.is_none() {
            return Err(refused_reply());
        }
        let folder = codex.and_then(Path::parent);
        // What a folder that is not trusted says is not even read.
        if project && !folder.is_some_and(|folder| trusted.contains(folder)) {
            continue;
        }
        let config: LayerConfig = wire::read(&layer.config).ok_or_else(unreadable)?;
        if let (true, Some(codex)) = (project, codex) {
            // A layer exists, empty, for a folder that only has skills.
            let keys: BTreeMap<String, IgnoredAny> =
                wire::read(&layer.config).ok_or_else(unreadable)?;
            let file: PathBuf = codex.join("config.toml");
            let hooks_only = keys.len() == 1 && keys.contains_key("hooks");
            if !keys.is_empty()
                && !open.shown.contains(&file)
                && !(hooks_only && hooks_shown(layers, open))
            {
                unshown.push(file);
            }
            out.other_profiles |= defines_profiles(&config);
        } else if KNOWN_LAYERS.contains(&kind) {
            out.approval = out.approval.or(config.approval_policy);
            out.reviewer = out.reviewer.or(config.approvals_reviewer);
            out.sandbox = out.sandbox.or(config.sandbox_mode);
            out.profile = out.profile.or(config.default_permissions);
            let write = config.sandbox_workspace_write.unwrap_or_default();
            roots = roots.or(write.writable_roots);
            workspace = [
                workspace[0].or(write.network_access),
                workspace[1].or(write.exclude_tmpdir_env_var),
                workspace[2].or(write.exclude_slash_tmp),
            ];
        } else {
            // A later Codex must not widen the rights without the user knowing.
            let keys: BTreeMap<String, Value> = wire::read(&layer.config).ok_or_else(unreadable)?;
            if RIGHTS_KEYS
                .iter()
                .any(|key| keys.get(*key).is_some_and(|value| !value.is_null()))
            {
                return Err(refused_reply());
            }
            out.other_profiles |= defines_profiles(&config);
        }
        out.model = out.model.or(config.model);
        out.effort = out.effort.or(config.model_reasoning_effort);
    }
    if !unshown.is_empty() {
        return Err(OpenFailure::FolderFiles { files: unshown });
    }
    let [network_access, exclude_tmpdir_env_var, exclude_slash_tmp] =
        workspace.map(|switch| switch.unwrap_or(false));
    out.workspace = Workspace {
        writable_roots: roots.unwrap_or_default(),
        network_access,
        exclude_tmpdir_env_var,
        exclude_slash_tmp,
    };
    Ok(out)
}

/// Whether the user was shown a `config.toml` that is no layer of its own. A linked worktree's
/// layer takes the hooks of the main checkout's file, and `Open` does not say where that
/// checkout is, so any such file counts.
fn hooks_shown(layers: &[wire::Layer], open: &Open) -> bool {
    open.shown.iter().any(|file| {
        let codex = file.parent();
        file.ends_with(".codex/config.toml")
            && !layers.iter().any(|layer| {
                let folder = layer.name.dot_codex_folder.as_deref().map(Path::new);
                folder == codex
            })
    })
}

/// The rights to ask for: the choice made here, else the user's own, else the narrow defaults.
/// `None` for a choice this version does not know.
pub(super) fn rights(
    trust: FolderSettings,
    chosen: Option<&str>,
    user: &Settings,
) -> Option<Rights> {
    let reviewer = user.reviewer.clone().unwrap_or_else(|| "user".into());
    let (approval, access) = match chosen {
        Some(value) => {
            let choice = CHOICES.iter().find(|choice| choice.value == value)?;
            (
                Approval::Name(choice.approval.into()),
                Access::Mode(choice.mode.into()),
            )
        }
        None => {
            // What Codex itself picks for a folder it does not trust.
            let fallback = if trust == FolderSettings::Without {
                "untrusted"
            } else {
                "on-request"
            };
            let approval = user.approval.clone();
            let access = match (&user.profile, &user.sandbox) {
                (Some(profile), _) => Access::Profile(profile.clone()),
                (None, Some(mode)) => Access::Mode(mode.clone()),
                (None, None) => Access::Mode("workspace-write".into()),
            };
            (
                approval.unwrap_or_else(|| Approval::Name(fallback.into())),
                access,
            )
        }
    };
    Some(Rights {
        approval,
        reviewer,
        access,
    })
}
