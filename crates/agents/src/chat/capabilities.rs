//! `agents.capabilities`, and what the daemon remembers of the tools it asked. A tool is asked
//! without a conversation; one question runs at a time for one command and program file.

use super::{command::tool_line, launch::unusable, probe, store as chats, trust::ToOpen, wire::*};
use crate::{
    command_path::{ResolvedCommand, plain_words, program_of},
    import::ImportRefusal,
    model::AgentsError,
    profile::{ToolProfile, chat_family},
    reserve::{program_name, tool_name},
    service::{AgentsService, Result},
};
use devbox_harness::adapter::{
    self, ChatFeatures, Family, FolderSettings, IgnoredOption, PastAsk, PastFound, Probed, Support,
    SupportItem, Tool,
};
use devbox_protocol::{Fail, Internal};
use std::{
    collections::HashMap,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::Instant;

/// How long an answer holds for a command whose program cannot be told.
const UNTOLD_FOR: Duration = Duration::from_secs(5 * 60);

/// The program file of a command: an update of the tool changes it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Program {
    /// Where the lookup found it, which is what is run.
    found: PathBuf,
    real: PathBuf,
    inode: u64,
    size: u64,
    modified: (i64, i64),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    /// The tool's name in the store.
    family: String,
    command: String,
    program: Option<Program>,
}

#[derive(Default)]
struct Slot {
    /// Held while the tool is asked.
    asking: tokio::sync::Mutex<()>,
    told: Mutex<Told>,
}

#[derive(Default)]
struct Told {
    /// How many questions were answered.
    count: u64,
    answer: Option<(Probed, Instant)>,
    /// Of a tool that does not say its version itself.
    version: Option<String>,
}

/// The tool a conversation of this daemon was last started with.
#[derive(Clone)]
struct Launched {
    key: Key,
    family: Family,
    version: Option<String>,
}

#[derive(Default)]
pub(super) struct Probes {
    slots: Mutex<HashMap<Key, Arc<Slot>>>,
    launched: Mutex<HashMap<String, Launched>>,
}

impl Probes {
    fn slot(&self, key: &Key) -> Arc<Slot> {
        super::locked(&self.slots)
            .entry(key.clone())
            .or_default()
            .clone()
    }

    /// The guard verified this launch after the initial cache lookup.
    /// Keep that evidence on the task, never in the shared probe slot.
    pub(super) fn guarded(&self, task: &str, version: &Option<String>) {
        if let Some(launch) = super::locked(&self.launched).get_mut(task) {
            launch.version.clone_from(version);
        }
    }

    fn forget(&self, family: &str) {
        super::locked(&self.slots).retain(|key, _| key.family != family);
    }
}

impl Slot {
    /// An answer to use instead of asking: one that came since `since`, or a remembered one.
    fn answer(&self, key: &Key, since: u64, fresh: bool) -> Option<Probed> {
        let told = super::locked(&self.told);
        let (probed, at) = told.answer.as_ref()?;
        let waited_for = told.count != since;
        let kept = matches!(probed, Probed::Ready { .. } | Probed::Old { .. })
            && (key.program.is_some() || at.elapsed() < UNTOLD_FOR);
        (waited_for || !fresh && kept).then(|| probed.clone())
    }
}

/// What the tool is known to do, without what was not seen to work.
fn features_with(tool: &dyn Tool, support: &[(SupportItem, Support)]) -> ChatFeatures {
    let yes = |item| support.contains(&(item, Support::Yes));
    let known = tool.features();
    ChatFeatures {
        stops_subagents: known.stops_subagents,
        steer: known.steer && yes(SupportItem::Steer),
        compact: known.compact && yes(SupportItem::Compact),
        work: known.work && yes(SupportItem::Work),
        slash_text: known.slash_text,
        images: known.images,
    }
}

/// Whether the word that starts the command is the tool itself. What runs behind a wrapper such
/// as `env` or `nice` can change without the wrapper's file doing so.
fn starts_the_tool(family: Family, command: &str) -> bool {
    let name = program_of(command).and_then(|word| Path::new(word).file_name());
    name.is_some_and(|name| match family {
        // The scripted tool is run by an interpreter.
        Family::Synthetic => name != "env",
        // Nobody knows what its program is, nor whether it takes `--version`.
        Family::Registered => false,
        family => name == program_name(family).as_str(),
    })
}

/// What a conversation drops of the profile's command. `None` when it cannot be read as words.
pub(super) fn ignored(family: Family, command: &str) -> Option<Vec<IgnoredOption>> {
    // It starts what the profile's `acp` says, all of it.
    if family == Family::Registered {
        return Some(Vec::new());
    }
    let words = plain_words(command)?;
    let name = program_name(family);
    let tool = |word: &String| word.rsplit('/').next() == Some(name.as_str());
    let tool = words.iter().position(tool);
    // Without the tool's own word those before the first option may name a personal script.
    let option = words.iter().position(|word| word.starts_with('-'));
    let option = option.unwrap_or(words.len());
    // Behind an option that word may be a value, and the options before it the tool's.
    let doubt = tool.is_some_and(|tool| option < tool);
    let from = match tool {
        Some(tool) if !doubt || family == Family::Claude => tool + 1,
        _ => option,
    };
    let mut found = adapter::tool(family).ignored(&words[from..]);
    if doubt && family == Family::Claude {
        found.iter_mut().for_each(|option| option.rights = false);
    }
    Some(found)
}

async fn key_of(profile: &ToolProfile, family: Family, found: Option<ResolvedCommand>) -> Key {
    let program = match found.filter(|_| starts_the_tool(family, &profile.command)) {
        Some(found) => {
            let real = tokio::fs::canonicalize(&found.program).await.ok();
            let meta = tokio::fs::metadata(&found.program).await.ok();
            real.zip(meta).map(|(real, meta)| Program {
                found: found.program,
                real,
                inode: meta.ino(),
                size: meta.len(),
                modified: (meta.mtime(), meta.mtime_nsec()),
            })
        }
        None => None,
    };
    Key {
        family: tool_name(family, &profile.id),
        command: match &profile.acp {
            Some(texts) => format!("{texts:?}"),
            None => profile.command.clone(),
        },
        program,
    }
}

impl AgentsService {
    pub async fn capabilities(self: &Arc<Self>, p: GetCapabilities) -> Result<ChatSupport> {
        let profile = crate::profile::resolve(&self.profiles, &p.profile).ok_or_else(|| {
            AgentsError::ProfileNotFound {
                id: p.profile.clone(),
            }
        })?;
        let Some(family) = chat_family(&profile) else {
            return Ok(ChatSupport::Unsupported);
        };
        if let Some(message) = unusable(family, &profile.command) {
            let message = message.to_owned();
            return Ok(ChatSupport::Terminal { message });
        }
        if family == Family::OpenCode {
            let folder = self.paths.data_dir.join("agent-probe");
            let home = self.paths.home.clone();
            let command = profile.command.clone();
            let until = tokio::time::Instant::now() + self.opening_limit();
            let checked = super::launch::call_tool(until, move || {
                let place = super::launch::place(&folder, &home, &command);
                adapter::opencode::check_locations(&place)
            })
            .await;
            if !matches!(checked, Ok(Ok(()))) {
                return Ok(ChatSupport::Terminal {
                    message: "OpenCode 설정 경로를 확인할 수 없어 터미널에서만 시작할 수 있습니다."
                        .into(),
                });
            }
        }
        let found = match self.resolve_chat_tool_with(&profile, p.fresh).await {
            Ok(found) => found,
            Err(Fail::Domain(AgentsError::ToolMissing { command })) => {
                return Ok(ChatSupport::Missing { command });
            }
            Err(error) => return Err(error),
        };
        let key = key_of(&profile, family, found.clone()).await;
        let (service, asked_of, fresh) = (self.clone(), profile.clone(), p.fresh);
        // A window that closes does not end a question another one may wait for.
        let asked = self.background.spawn(async move {
            let asked = service.ask_tool(&asked_of, found, family, key, fresh);
            asked.await
        });
        // What a panic said could quote the tool, so it is not logged.
        let gone = |_| Fail::Internal("ask a tool: the question was not answered".into());
        let probed = asked.await.map_err(gone)??;
        let (told_name, version, models, support) = match probed {
            Probed::Ready {
                name,
                version,
                models,
                support,
            } => (name, version, models, support),
            Probed::SignIn => return Ok(ChatSupport::SignIn),
            Probed::Old { version, needs } => return Ok(ChatSupport::Old { version, needs }),
            Probed::Failed { message } => return Ok(ChatSupport::Failed { message }),
        };
        let tool = adapter::tool(family);
        let name = tool_name(family, &profile.id);
        let worked = self.db.read(move |c| chats::worked(c, &name)).await;
        Ok(ChatSupport::Ready {
            name: told_name,
            version,
            worked: worked.internal("read the version that worked")?,
            models,
            permissions: tool.permissions(FolderSettings::NotAsked, &[], &profile.command),
            features: features_with(tool, &support),
            support,
            ignored: ignored(family, &profile.command),
        })
    }

    async fn ask_tool(
        &self,
        profile: &ToolProfile,
        found: Option<ResolvedCommand>,
        family: Family,
        key: Key,
        fresh: bool,
    ) -> Result<Probed> {
        let slot = self.chats.probes.slot(&key);
        let since = super::locked(&slot.told).count;
        let _asking = slot.asking.lock().await;
        // Those who waited do not each start it while the daemon stops.
        if self.stop.is_cancelled() {
            return Err(stopping());
        }
        if let Some(probed) = slot.answer(&key, since, fresh) {
            return Ok(probed);
        }
        let tool = adapter::tool(family);
        // It is started like for a first opening, and neither may begin while the other runs.
        let _turn = if tool.opens_alone() {
            let turn = self.chats.firsts.wait(&key.family, self.turn_limit());
            tokio::select! {
                turn = turn => Some(turn),
                () = self.stop.cancelled() => return Err(stopping()),
            }
        } else {
            None
        };
        let rpc = matches!(family, Family::Pi | Family::Omp);
        super::locked(&slot.told).answer = None;
        let started = Instant::now();
        let mut line = tool_line(profile, found, &[]);
        // The probe runs before folder consent. Options may load settings or extensions.
        let Some(deferred) =
            super::command::prepare_probe(&mut line, profile, family, &self.paths.home)
        else {
            return Ok(Probed::Failed {
                message: super::launch::CHAINED.into(),
            });
        };
        let (arguments, asking) = tool.probe(env!("CARGO_PKG_VERSION"));
        let folder = self.paths.data_dir.join("agent-probe");
        let limit = tool.probe_limit();
        let stop = self.stop.cancelled();
        let mut probed = probe::run_until(&line, &arguments, &folder, asking, limit, stop).await;
        if deferred && matches!(probed, Probed::SignIn) {
            // Credentials may come from the omitted file. The actual opening decides.
            probed = Probed::Ready {
                name: None,
                version: None,
                models: None,
                support: tool.support().to_vec(),
            };
        }
        let mut told_version = None;
        if let Some(program) = &key.program {
            let read = async {
                tokio::select! {
                    read = probe::read_version(family,&program.found,&folder) => read,
                    () = self.stop.cancelled() => None,
                }
            };
            match &mut probed {
                Probed::Ready { version, .. } if version.is_none() => {
                    told_version = read.await;
                    version.clone_from(&told_version);
                }
                // One that is not too old would contradict what the tool did.
                Probed::Old { version, needs } if version.is_empty() => {
                    let lower = |read: &String| adapter::older(read, needs) == Some(true);
                    *version = read.await.filter(lower).unwrap_or_default();
                }
                _ => {}
            }
        }
        // What a stopping daemon gave up is not an answer of the tool.
        if self.stop.is_cancelled() {
            return Err(stopping());
        }
        let state = match &probed {
            Probed::Ready { .. } => "ready",
            Probed::SignIn => "signIn",
            Probed::Old { .. } => "old",
            Probed::Failed { .. } => "failed",
        };
        let ms = started.elapsed().as_millis() as u64;
        tracing::info!(profile = %profile.id, ms, state, "asked a tool what it can do");
        let mut told = super::locked(&slot.told);
        told.count += 1;
        told.answer = Some((probed.clone(), Instant::now()));
        // Pi and omp name their version in the probe answer. It must expire
        // with that answer, including when another probe fails.
        if !rpc {
            told.version = told_version.or(told.version.take());
        }
        Ok(probed)
    }

    /// Reads from the probe folder. No new folder answer is stored.
    pub(crate) async fn read_past(
        self: &Arc<Self>,
        profile: &ToolProfile,
        family: Family,
        ask: PastAsk,
    ) -> Result<std::result::Result<PastFound, ImportRefusal>> {
        if unusable(family, &profile.command).is_some() || !super::command::reader(family, &profile.command) {
            return Ok(Err(ImportRefusal::Failed));
        }
        let found = self.resolve_chat_tool(profile).await?;
        let (PastAsk::List { folder, .. } | PastAsk::One { folder, .. }) = &ask;
        let work = folder.clone();
        let Some((arguments, reader)) = adapter::tool(family).read_past(ask) else {
            return Ok(Err(ImportRefusal::Failed));
        };
        let line = tool_line(profile, found, &[]);
        let profile = profile.clone();
        let service = self.clone();
        // A window that closes leaves no tool behind that nobody waits for.
        let reading = self.background.spawn(async move {
            let folder = service.paths.data_dir.join("agent-probe");
            let stop = service.stop.cancelled();
            let open = ToOpen {
                family,
                profile: &profile.id,
                acp: profile.acp.as_deref(),
                work: &work,
                owner: &work,
                command: &profile.command,
                permission: None,
            };
            let Ok(Some(settings)) = service.read_settings(&open).await else {
                return Err(devbox_harness::adapter::PastRefusal::FolderSettings);
            };
            let shell = probe::Shell::of(&line, &folder, settings.variables);
            let recheck = settings.recheck.then_some(&open);
            probe::read_past(
                &service,
                recheck,
                shell,
                &arguments,
                reader,
                probe::READ,
                stop,
            )
            .await
        });
        // What a panic said could quote a conversation, so it is not logged.
        let gone = |_| Fail::Internal("read past conversations: the tool gave no answer".into());
        Ok(reading.await.map_err(gone)?.map_err(Into::into))
    }

    /// What is remembered of the tool that is about to start a conversation: its features, and
    /// the version of one that does not say it. The tool is not asked.
    pub(super) async fn starting_tool(
        &self,
        task: &str,
        profile: &ToolProfile,
        found: Option<ResolvedCommand>,
        family: Family,
    ) -> (Option<ChatFeatures>, Option<String>) {
        let key = key_of(profile, family, found).await;
        let rpc = matches!(family, Family::Pi | Family::Omp);
        let (features, version) = {
            let slot = super::locked(&self.chats.probes.slots).get(&key).cloned();
            match slot {
                Some(slot) => {
                    let told = super::locked(&slot.told);
                    let current = |at: &Instant| key.program.is_some() || at.elapsed() < UNTOLD_FOR;
                    let fallback = if rpc { None } else { told.version.clone() };
                    match &told.answer {
                        Some((
                            Probed::Ready {
                                support, version, ..
                            },
                            at,
                        )) if current(at) => {
                            let features = features_with(adapter::tool(family), support);
                            (Some(features), if rpc { version.clone() } else { fallback })
                        }
                        _ => (None, fallback),
                    }
                }
                None => (None, None),
            }
        };
        let launched = Launched {
            key,
            family,
            version: version.clone(),
        };
        super::locked(&self.chats.probes.launched).insert(task.to_owned(), launched);
        (features, version)
    }

    /// Whether a tool that the user registered has said lately that it opens no conversation again.
    /// It is not asked here, and what the other tools do is known without asking.
    pub(crate) async fn reopens_nothing(&self, profile: &ToolProfile) -> bool {
        let key = key_of(profile, Family::Registered, None).await;
        let slot = super::locked(&self.chats.probes.slots).get(&key).cloned();
        slot.is_some_and(|slot| match &super::locked(&slot.told).answer {
            Some((Probed::Ready { support, .. }, at)) => {
                at.elapsed() < UNTOLD_FOR && support.contains(&(SupportItem::Resume, Support::No))
            }
            _ => false,
        })
    }

    /// The version for an opening that named none: the remembered one. Without one it is read
    /// now and stored when it is there.
    pub(super) fn unnamed_version(&self, task: &str, generation: u32) -> Option<String> {
        let launched = super::locked(&self.chats.probes.launched)
            .get(task)
            .cloned()?;
        if launched.version.is_some() {
            return launched.version;
        }
        let program = launched.key.program.clone()?;
        let service = self.chats.service().ok()?;
        let task = task.to_owned();
        self.background.spawn(async move {
            let folder = service.paths.data_dir.join("agent-probe");
            let read = tokio::select! {
                read = probe::read_version(launched.family,&program.found,&folder) => read,
                () = service.stop.cancelled() => return,
            };
            let Some(read) = read else {
                return;
            };
            if !matches!(launched.family, Family::Pi | Family::Omp) {
                let slot = service.chats.probes.slot(&launched.key);
                super::locked(&slot.told).version = Some(read.clone());
            }
            // The opening may not be stored yet, which would take the version off again.
            for _ in 0..100 {
                let read = read.clone();
                let stored = service
                    .chat_write(&task, generation, move |_, chat, _| {
                        if chat.record.process == super::model::ChatProcess::Starting {
                            return Ok(false);
                        }
                        chat.record.version.get_or_insert(read);
                        Ok(true)
                    })
                    .await;
                if !matches!(stored, Ok(super::ChatWrite::Done(false)))
                    || service.stop.is_cancelled()
                {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        });
        None
    }

    /// After a tool could not open for a reason its remembered answer may not show.
    pub(super) fn forget_tool(&self, name: &str) {
        self.chats.probes.forget(name);
    }
}

fn stopping() -> Fail<AgentsError> {
    Fail::Internal("ask a tool: the daemon is stopping".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_follows_the_tools_own_word_is_looked_at() {
        const PROMPTS: &str = "--permission-prompt-tool";
        use Family::{Antigravity, Claude, Codex, OpenCode, Registered};
        let cases: [(Family, &str, Option<&[&str]>); 28] = [
            (Claude, "claude hi", Some(&["hi"])),
            (Claude, "/opt/claude 'fix it' --verbose", Some(&["fix it"])),
            (Claude, "~/.local/bin/claude 'fix it'", Some(&["fix it"])),
            (Claude, "'/opt/my tools/claude' hi", Some(&["hi"])),
            (Claude, "/opt/claude@2/bin/claude hi", Some(&["hi"])),
            (Claude, "env A=1 claude hi", Some(&["hi"])),
            (Claude, "claude", Some(&[])),
            (Claude, "npx claude", Some(&[])),
            (Claude, "npx -y claude hi", Some(&["hi"])),
            (Claude, "nice claude hi", Some(&["hi"])),
            (Claude, "nice -n 5 claude --verbose", Some(&[])),
            (
                Claude,
                "npx claude --permission-prompt-tool x",
                Some(&[PROMPTS]),
            ),
            // No word is the tool's: those before the first option may name it.
            (Claude, "npx @anthropic-ai/claude-code", Some(&[])),
            (
                Claude,
                "npx @anthropic-ai/claude-code --permission-prompt-tool x",
                Some(&[PROMPTS]),
            ),
            (Claude, "claude --settings \"$HOME/x.json\"", Some(&[])),
            (Codex, "codex --sandbox x", Some(&["--sandbox"])),
            (Codex, "npx codex --sandbox x", Some(&["--sandbox"])),
            // The word may be the value of an option of the tool's.
            (
                Codex,
                "npx @openai/codex@latest --sandbox read-only --cd ~/src/codex",
                Some(&["--sandbox", "--cd"]),
            ),
            (
                Codex,
                "npx -y codex --sandbox x",
                Some(&["-y", "--sandbox"]),
            ),
            (Codex, "codex && true", None),
            (Antigravity, "agy --mode plan", Some(&["--mode"])),
            (Antigravity, "agy --sandbox --log-file x", Some(&[])),
            (Antigravity, "nice agy --mode plan", Some(&["--mode"])),
            (Antigravity, "nice -n 5 agy", Some(&[])),
            (
                Antigravity,
                "env A=1 ~/bin/agy --mode plan",
                Some(&["--mode"]),
            ),
            // The tool's name in the store is no word of its command.
            (
                Antigravity,
                "~/antigravity/run --mode plan",
                Some(&["--mode"]),
            ),
            (OpenCode, "opencode --model x", Some(&[])),
            (Registered, "goose --mode \"$X\"", Some(&[])),
        ];
        for (family, command, expected) in cases {
            let found = ignored(family, command);
            let names = found.as_ref().map(|found| {
                let names = found.iter().map(|option| option.name.as_str());
                names.collect::<Vec<_>>()
            });
            assert_eq!(names.as_deref(), expected, "{command}");
        }

        let rights = |command: &str| {
            let found = ignored(Claude, command).expect("words");
            found.iter().map(|option| option.rights).collect::<Vec<_>>()
        };
        let hidden = "npx @anthropic-ai/claude-code --dangerously-skip-permissions \
                      --add-dir ~/src/claude --permission-prompt-tool x";
        assert_eq!(rights(hidden), [false]);
        assert_eq!(rights("nice claude --permission-prompt-tool x"), [true]);
        for (command, said) in [
            ("agy --mode plan", true),
            ("agy --mode=plan --sandbox", false),
        ] {
            let found = ignored(Antigravity, command).expect("words");
            assert_eq!(found.len(), 1, "{command}");
            assert_eq!(found[0].rights, said, "{command}");
        }
    }

    #[tokio::test]
    async fn only_the_tools_own_program_is_told() {
        let cases = [
            (Family::Codex, "codex --enable x", true),
            (Family::Codex, "/usr/bin/codex", true),
            (Family::Codex, "env codex", false),
            (Family::Codex, "env FOO=1 codex", false),
            (Family::Codex, "/usr/bin/env codex", false),
            (Family::Codex, "npx codex", false),
            (Family::Claude, "claude --model opus", true),
            (Family::Claude, "npx claude", false),
            (Family::Synthetic, "python3 tool.py", true),
            (Family::Synthetic, "env python3 tool.py", false),
            (Family::Antigravity, "agy --mode plan", true),
            (Family::Antigravity, "npx agy", false),
            (Family::OpenCode, "/usr/bin/opencode", true),
            (Family::OpenCode, "env opencode", false),
            (Family::Pi, "pi --offline", true),
            (Family::Pi, "npx pi", false),
            (Family::Omp, "/usr/bin/omp", true),
            (Family::Omp, "env omp", false),
            (Family::Omp, "npx omp", false),
            (Family::Registered, "goose", false),
        ];
        for (family, command, told) in cases {
            let profile: ToolProfile = serde_json::from_value(serde_json::json!({
                "id":"p","label":"p","command":command,"hooks":"codex"
            }))
            .expect("profile");
            let found = ResolvedCommand {
                program: "/bin/sh".into(),
                source: crate::command_path::CommandSource::ServicePath,
                version: None,
            };
            let key = key_of(&profile, family, Some(found)).await;
            assert_eq!(key.program.is_some(), told, "{command}");
        }
    }
}
