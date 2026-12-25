//! One value for everything the user confirms of a personal schedule, over fixed bytes.
//!
//! The definitions are taken apart without `..`: a field added later stops the compiler here.
//! Such a field goes to the end of its part and only when it is not the default. Otherwise the
//! update that brings it would undo every confirmation.
use crate::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// `steps` are what the schedule starts, in that order.
pub(crate) fn digest(schedule: &ScheduleDef, steps: &[RunDef]) -> String {
    let ScheduleDef {
        id,
        task,
        cron,
        tz,
        missed,
    } = schedule;
    let mut bytes = Bytes(Sha256::new_with_prefix("devbox-schedule-1\n"));
    bytes.text(id);
    bytes.text(task);
    bytes.text(cron);
    bytes.optional(tz.as_deref());
    bytes.text(match missed {
        MissedPolicy::Skip => "skip",
        MissedPolicy::RunOnce => "runOnce",
    });
    bytes.count(steps.len());
    for step in steps {
        bytes.step(step);
    }
    format!("{:x}", bytes.0.finalize())
}

/// Numbers are little endian. Every text and every list says its length first, so that
/// nothing can move from one field into the next.
struct Bytes(Sha256);

impl Bytes {
    fn count(&mut self, count: usize) {
        self.0.update((count as u64).to_le_bytes());
    }
    fn number(&mut self, number: u32) {
        self.0.update(number.to_le_bytes());
    }
    fn text(&mut self, text: &str) {
        self.count(text.len());
        self.0.update(text);
    }
    fn optional(&mut self, text: Option<&str>) {
        self.0.update([u8::from(text.is_some())]);
        if let Some(text) = text {
            self.text(text);
        }
    }
    fn texts(&mut self, texts: &[String]) {
        self.count(texts.len());
        for text in texts {
            self.text(text);
        }
    }

    fn step(&mut self, step: &RunDef) {
        match step {
            RunDef::Task(TaskDef {
                id,
                command,
                cwd,
                env,
                target,
                depends_on,
                worktree,
                secrets,
            }) => {
                self.text("task");
                self.command(id, command, cwd, env, secrets, depends_on);
                self.place(*target, worktree);
            }
            RunDef::Service(ServiceDef {
                id,
                command,
                cwd,
                env,
                target,
                depends_on,
                worktree,
                secrets,
                restart,
                restart_sec,
                start_limit,
                ports_hint,
                ready_timeout_sec,
            }) => {
                self.text("service");
                self.command(id, command, cwd, env, secrets, depends_on);
                self.text(match restart {
                    RestartPolicy::No => "no",
                    RestartPolicy::OnFailure => "onFailure",
                    RestartPolicy::Always => "always",
                });
                self.number(*restart_sec);
                let StartLimit {
                    burst,
                    interval_sec,
                } = start_limit;
                self.number(*burst);
                self.number(*interval_sec);
                self.count(ports_hint.len());
                for port in ports_hint {
                    self.0.update(port.to_le_bytes());
                }
                self.number(*ready_timeout_sec);
                self.place(*target, worktree);
            }
            RunDef::Schedule(_) => unreachable!("nothing depends on a schedule"),
        }
    }

    fn command(
        &mut self,
        id: &str,
        command: &str,
        cwd: &Option<String>,
        env: &BTreeMap<String, String>,
        secrets: &[String],
        depends_on: &[String],
    ) {
        self.text(id);
        self.text(command);
        // Never empty for what a user saved; a start without a folder is refused.
        self.text(cwd.as_deref().unwrap_or_default());
        self.count(env.len());
        for (name, value) in env {
            self.text(name);
            self.text(value);
        }
        self.texts(secrets);
        self.texts(depends_on);
    }

    /// Personal work has neither today. Should it ever, the confirmation covers it.
    fn place(&mut self, target: RunTarget, worktree: &Option<String>) {
        match target {
            RunTarget::Linux => {}
            RunTarget::Windows => self.text("windows"),
        }
        if let Some(worktree) = worktree {
            self.text("worktree");
            self.text(worktree);
        }
    }
}

use crate::{folder_identity::FolderIds, personal::stored_folder};
/// Keep the definition prefix separately so the timer can maintain its cursor without
/// waiting for mounts. Only the complete digest authorizes a start.
pub(crate) fn bind(definitions: &str, steps: &[RunDef], folders: &FolderIds) -> String {
    let mut bytes = Bytes(Sha256::new_with_prefix("devbox-schedule-folders-1\n"));
    bytes.text(definitions);
    for def in steps {
        let Some(id) = folders.get(stored_folder(def)) else {
            return format!("{definitions}:unavailable");
        };
        bytes.text(id);
    }
    format!("{definitions}:{:x}", bytes.0.finalize())
}
