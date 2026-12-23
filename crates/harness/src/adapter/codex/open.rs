//! Opening: the handshake, the rights the thread is asked for and whether it got them.

use super::wire::{self, Approval, LayerConfig, ListedModel, Model};
use super::{CODEX_MIN_VERSION, Pending, Phase, Session, codex_version, message};
use crate::adapter::ItemUpdate;
use crate::adapter::{Event, FolderSettings, Open, OpenFailure, Step, older};
use crate::model::text::{clean, cut_end, short_id};
use crate::model::{
    ChatItemBody, ChatModel, NoticeCode, NoticeLevel, ReportedPermission, ReportedSettings,
};
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub(super) struct Choice {
    pub value: &'static str,
    pub label: &'static str,
    pub note: &'static str,
    approval: &'static str,
    mode: &'static str,
}

/// Narrowest first.
pub(super) const CHOICES: [Choice; 3] = [
    Choice {
        value: "read-only",
        label: "읽기만",
        note: "파일을 고치거나 명령으로 쓰지 못합니다",
        approval: "on-request",
        mode: "read-only",
    },
    Choice {
        value: "workspace",
        label: "폴더 안에서 쓰기",
        note: "작업 폴더 안만 고치고 그 밖은 먼저 묻습니다",
        approval: "on-request",
        mode: "workspace-write",
    },
    Choice {
        value: "full",
        label: "모두 허용",
        note: "묻지 않고 이 PC의 모든 파일과 네트워크를 씁니다",
        approval: "never",
        mode: "danger-full-access",
    },
];

/// The sandbox modes and what a reply calls them.
const SANDBOXES: [(&str, &str); 3] = [
    ("read-only", "readOnly"),
    ("workspace-write", "workspaceWrite"),
    ("danger-full-access", "dangerFullAccess"),
];

/// The largest conversation id an actor keeps.
const MAX_CONVERSATION: usize = 1024;
const MAX_MODELS: usize = 500;
/// Of one model.
const MAX_EFFORTS: usize = 32;

/// The writable folders and network of the user's `sandbox_workspace_write`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Workspace {
    writable_roots: Vec<String>,
    network_access: bool,
    exclude_tmpdir_env_var: bool,
    exclude_slash_tmp: bool,
}

/// What `config/read` says that counts.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Settings {
    // From the user's own layers: a folder never widens the rights.
    approval: Option<Approval>,
    reviewer: Option<String>,
    sandbox: Option<String>,
    profile: Option<String>,
    workspace: Workspace,
    // From the user's layers and those of trusted folders.
    model: Option<String>,
    effort: Option<String>,
    /// A trusted folder defines permission profiles.
    folder_profiles: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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
    approval: Approval,
    reviewer: String,
    access: Access,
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
fn projects(open: &Open) -> Option<Map<String, Value>> {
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

fn settings(layers: &[wire::Layer], open: &Open) -> Result<Settings, OpenFailure> {
    let unreadable = || OpenFailure::Tool {
        message: "Codex의 설정 답을 읽지 못했습니다.".into(),
    };
    let trusted = trusted(open);
    let mut out = Settings::default();
    let mut workspace: [Option<bool>; 3] = [None; 3];
    let mut roots = None;
    let mut unshown = Vec::new();
    for layer in layers {
        let project = layer.name.kind == "project";
        let codex = layer.name.dot_codex_folder.as_deref().map(Path::new);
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
            out.folder_profiles |= config.permissions.is_some_and(|map| !map.is_empty());
        } else {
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
fn rights(open: &Open, user: &Settings) -> Option<Rights> {
    let reviewer = user.reviewer.clone().unwrap_or_else(|| "user".into());
    let (approval, access) = match &open.settings.permission {
        Some(value) => {
            let choice = CHOICES.iter().find(|choice| choice.value == value)?;
            (
                Approval::Name(choice.approval.into()),
                Access::Mode(choice.mode.into()),
            )
        }
        None => {
            // What Codex itself picks for a folder it does not trust.
            let fallback = if open.trust == FolderSettings::Without {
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

/// Whether a value can be sent back to Codex as it was listed.
fn choosable(value: &str) -> bool {
    !value.is_empty() && message(value) == value
}

/// The models the app may offer, in Codex's words. What cannot be read or chosen is left out, as
/// is what goes over the limits.
fn offered(listed: &[Box<RawValue>]) -> Vec<ChatModel> {
    listed
        .iter()
        .filter_map(|entry| wire::read::<ListedModel>(entry))
        .filter(|model| !model.hidden && choosable(&model.model))
        .take(MAX_MODELS)
        .map(|model| {
            let name = model.display_name.filter(|name| !name.is_empty());
            let efforts = model.supported_reasoning_efforts.into_iter();
            ChatModel {
                label: message(name.as_deref().unwrap_or(&model.model)),
                value: model.model,
                efforts: efforts
                    .map(|effort| effort.reasoning_effort)
                    .filter(|effort| choosable(effort))
                    .take(MAX_EFFORTS)
                    .collect(),
                default_effort: model
                    .default_reasoning_effort
                    .filter(|effort| choosable(effort)),
                is_default: model.is_default,
            }
        })
        .collect()
}

fn default_effort(models: &[Model], model: &str) -> Option<String> {
    let found = models.iter().find(|known| known.model == model)?;
    found.default_reasoning_effort.clone()
}

impl Session {
    pub(super) fn initialize(&mut self, step: &mut Step) {
        let version = &self.0.open.client;
        let params = json!({
            "clientInfo": {"name": "devbox", "title": "Devbox", "version": version},
            "capabilities": {"experimentalApi": true, "requestAttestation": false},
        });
        self.request(step, Pending::Initialize, "initialize", params);
    }

    /// A reply to one of the requests of the opening.
    pub(super) fn opening(&mut self, step: &mut Step, pending: Pending, result: &RawValue) {
        if self.0.phase != Phase::Opening {
            return;
        }
        let failed = match pending {
            Pending::Initialize => self.initialized(step, result),
            Pending::Account => wire::read::<wire::Account>(result).map(|reply| {
                if reply.account.is_none() && reply.requires_openai_auth {
                    self.fail(step, OpenFailure::SignIn);
                } else {
                    self.0.signed_in = true;
                    self.start_thread(step);
                }
            }),
            Pending::Models => wire::read::<wire::Models>(result).and_then(|reply| {
                let data = reply.data.iter();
                let models = data.map(|entry| wire::read(entry)).collect::<Option<_>>()?;
                step.events.push(Event::Models(offered(&reply.data)));
                self.0.models = Some(models);
                self.start_thread(step);
                Some(())
            }),
            Pending::Config => wire::read::<wire::Config>(result).map(|reply| {
                match settings(&reply.layers, &self.0.open) {
                    Ok(settings) => {
                        self.0.config = Some(settings);
                        self.start_thread(step);
                    }
                    Err(failure) => self.fail(step, failure),
                }
            }),
            Pending::Thread => wire::read::<wire::ThreadReply>(result).map(|reply| {
                self.opened(step, reply);
            }),
            Pending::Skills | Pending::Turn { .. } | Pending::Steer { .. } => Some(()),
        };
        if failed.is_none() {
            let message = "Codex의 답을 읽지 못했습니다.".into();
            self.fail(step, OpenFailure::Tool { message });
        }
    }

    fn initialized(&mut self, step: &mut Step, result: &RawValue) -> Option<()> {
        let reply: wire::Initialized = wire::read(result)?;
        self.0.version = codex_version(&reply.user_agent);
        if let Some(version) = &self.0.version
            && older(version, CODEX_MIN_VERSION) == Some(true)
        {
            let version = version.clone();
            self.fail(step, OpenFailure::TooOld { version });
            return Some(());
        }
        let folder = self.0.open.folder.to_string_lossy().into_owned();
        self.tell(step, json!({"method": "initialized"}).to_string());
        let account = json!({"refreshToken": false});
        self.request(step, Pending::Account, "account/read", account);
        self.request(step, Pending::Models, "model/list", json!({}));
        let config = json!({"cwd": folder, "includeLayers": true});
        self.request(step, Pending::Config, "config/read", config);
        self.ask_skills(step);
        Some(())
    }

    pub(super) fn ask_skills(&mut self, step: &mut Step) {
        let folder = self.0.open.folder.to_string_lossy().into_owned();
        let params = json!({"cwds": [folder]});
        self.request(step, Pending::Skills, "skills/list", params);
    }

    /// Sends `thread/start` or `thread/resume` once everything it depends on is here.
    fn start_thread(&mut self, step: &mut Step) {
        let (true, Some(models), Some(user)) = (self.0.signed_in, &self.0.models, &self.0.config)
        else {
            return;
        };
        let open = &self.0.open;
        let Some(projects) = projects(open) else {
            let message = "폴더 경로를 읽을 수 없습니다.".into();
            self.fail(step, OpenFailure::Tool { message });
            return;
        };
        let Some(rights) = rights(open, user) else {
            self.fail(step, OpenFailure::OtherSettings);
            return;
        };
        if matches!(rights.access, Access::Profile(_)) && user.folder_profiles {
            self.fail(step, OpenFailure::OtherSettings);
            return;
        }

        let write = &user.workspace;
        let mut config = json!({
            "projects": projects,
            "sandbox_workspace_write": {
                "writable_roots": write.writable_roots,
                "network_access": write.network_access,
                "exclude_tmpdir_env_var": write.exclude_tmpdir_env_var,
                "exclude_slash_tmp": write.exclude_slash_tmp,
            },
        });
        let mut params = json!({
            "cwd": open.folder,
            "approvalPolicy": rights.approval,
            "approvalsReviewer": rights.reviewer,
        });
        match &rights.access {
            Access::Mode(mode) => params["sandbox"] = json!(mode),
            Access::Profile(name) => params["permissions"] = json!(name),
        }

        let mut model = open.settings.model.clone();
        let mut effort = open.settings.effort.clone();
        let method = match &open.conversation {
            Some(conversation) => {
                // A resumed thread would otherwise go on with what it last had.
                let usual = models.iter().find(|known| known.is_default);
                model = model
                    .or_else(|| user.model.clone())
                    .or_else(|| usual.map(|known| known.model.clone()));
                effort = effort.or_else(|| user.effort.clone()).or_else(|| {
                    model
                        .as_deref()
                        .and_then(|model| default_effort(models, model))
                });
                params["threadId"] = json!(conversation.id);
                params["excludeTurns"] = json!(true);
                "thread/resume"
            }
            None => "thread/start",
        };
        if let Some(model) = model {
            params["model"] = json!(model);
        }
        if let Some(effort) = effort {
            config["model_reasoning_effort"] = json!(effort);
        }
        params["config"] = config;
        self.0.rights = Some(rights);
        self.request(step, Pending::Thread, method, params);
    }

    /// Whether the thread has what was asked for.
    fn as_asked(&self, reply: &wire::ThreadReply) -> bool {
        let (Some(rights), Some(user)) = (&self.0.rights, &self.0.config) else {
            return false;
        };
        if !reply.approval_policy.same(&rights.approval)
            || reply.approvals_reviewer != rights.reviewer
        {
            return false;
        }
        match &rights.access {
            Access::Profile(name) => reply
                .active_permission_profile
                .as_ref()
                .is_some_and(|profile| profile.id == *name),
            Access::Mode(mode) => {
                let sandbox = &reply.sandbox;
                let kind = SANDBOXES.iter().find(|(sent, _)| sent == mode);
                if kind.is_none_or(|(_, kind)| sandbox.kind != *kind) {
                    return false;
                }
                sandbox.kind != "workspaceWrite"
                    || sandbox.network() == user.workspace.network_access
                        && sandbox
                            .writable_roots
                            .iter()
                            .all(|root| user.workspace.writable_roots.contains(root))
            }
        }
    }

    fn opened(&mut self, step: &mut Step, reply: wire::ThreadReply) {
        let asked = self.0.open.conversation.as_ref();
        if asked.is_some_and(|conversation| conversation.id != reply.thread.id) {
            self.fail(step, OpenFailure::OtherConversation);
            return;
        }
        if !self.as_asked(&reply) {
            self.fail(step, OpenFailure::OtherSettings);
            return;
        }
        if reply.thread.id.len() > MAX_CONVERSATION {
            let message = "Codex의 대화 ID가 너무 깁니다.".into();
            self.fail(step, OpenFailure::Tool { message });
            return;
        }
        self.0.phase = Phase::Opened;
        self.0.stderr = String::new();
        self.0.thread = Some(reply.thread.id.clone());
        self.0.model = Some(reply.model.clone());
        self.0.effort = reply
            .reasoning_effort
            .clone()
            .or_else(|| default_effort(self.0.models.as_deref().unwrap_or_default(), &reply.model));
        step.events.push(Event::Opened {
            conversation: reply.thread.id.clone(),
            version: self.0.version.as_deref().map(short_id),
            replaced: false,
        });
        step.events.push(Event::Reported(ReportedSettings {
            model: self.0.model.as_deref().map(message),
            effort: self.0.effort.as_deref().map(message),
            permission: Some(permission(&reply)),
        }));
        self.notice_profile(step);
    }

    /// The limits of the user's own permission profile do not come along with a level chosen
    /// here, so that is said.
    fn notice_profile(&mut self, step: &mut Step) {
        let profile = self
            .0
            .config
            .as_ref()
            .and_then(|user| user.profile.as_ref());
        let (Some(profile), Some(_)) = (profile, &self.0.open.settings.permission) else {
            return;
        };
        let mut name = clean(profile);
        cut_end(&mut name, 256);
        step.events.push(Event::Item(ItemUpdate {
            key: "permission-profile".into(),
            turn: None,
            open: false,
            body: ChatItemBody::Notice {
                level: NoticeLevel::Warning,
                code: NoticeCode::Tool,
                text: format!(
                    "여기서 고른 권한으로 실행합니다. Codex 설정의 권한 프로필 \"{name}\"에 \
                     적힌 제한은 적용되지 않습니다."
                ),
            },
        }));
    }
}

/// What the reply says the thread may do.
fn permission(reply: &wire::ThreadReply) -> ReportedPermission {
    let profile = reply.active_permission_profile.as_ref();
    let sandbox = &reply.sandbox;
    let approval = reply.approval_policy.word();
    let access = profile.map_or(sandbox.kind.as_str(), |profile| &profile.id);
    let mut detail = format!("{approval} · {access}");
    if sandbox.network() {
        detail.push_str(" · network");
    }
    if !sandbox.writable_roots.is_empty() {
        detail.push_str(&format!(" · +{}", sandbox.writable_roots.len()));
    }
    // A model that approves in the user's place makes "asks first" untrue.
    let reviewer = &reply.approvals_reviewer;
    let users = reviewer == "user";
    if !users {
        detail.push_str(&format!(" · {reviewer}"));
    }
    let value = CHOICES
        .iter()
        .filter(|_| users)
        .find(|choice| {
            let kind = SANDBOXES.iter().find(|(mode, _)| *mode == choice.mode);
            profile.is_none()
                && choice.approval == approval
                && kind.is_some_and(|(_, kind)| sandbox.kind == *kind)
        })
        .map(|choice| choice.value.to_owned());
    ReportedPermission {
        value,
        detail: message(&detail),
    }
}
