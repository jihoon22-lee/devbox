//! The tool may exit between a launch-scoped report and the watcher's quiet check.
use super::*;
use crate::{
    chat::store::{self, ReadChat},
    service::{AgentsService, now_ms},
    tracker::{self, Diagnostic},
};

impl Binding {
    // Used on the preview copy and in the final launch transaction only.
    pub(crate) fn select_switch(&mut self, task: &mut AgentTask) {
        task.tool_exited = false;
        if let Some(thread) = self.thread_id.clone() {
            self.report_session(task, thread, true, now_ms());
        }
    }
}

impl AgentsService {
    pub(crate) async fn codex_switch_plan(
        &self,
        mut task: AgentTask,
        mut candidate: Binding,
    ) -> Result<TerminalPlan> {
        let (profile, family) = self.chat_profile(&task, "codex")?;
        if blocked(&profile) {
            return Err(changed().into());
        }
        let root = self.paths.home.join(".codex/sessions");
        let workdir = task.workdir.clone();
        let check = candidate.clone();
        tokio::task::spawn_blocking(move || {
            let latest = tracker::refresh(&root, &workdir, &check)?;
            if latest.turn_id != check.turn_id
                || latest.turn_offset != check.turn_offset
                || !check
                    .rollout_stamp
                    .as_ref()
                    .zip(latest.rollout_stamp.as_ref())
                    .is_some_and(|(a, b)| a.file.matches(&b.file))
            {
                return Err(Diagnostic::Invalid);
            }
            Ok(())
        })
        .await
        .internal("check the reported Codex turn")?
        .map_err(|diagnostic| AgentsError::SessionMetadata { diagnostic })?;

        candidate.select_switch(&mut task);
        let mut plan = if task.was_chat {
            let id = task.id.clone();
            let ReadChat::Found(chat) = self
                .db
                .read(move |tx| store::read(tx, &id))
                .await
                .internal("read moved chat")?
            else {
                return Err(changed().into());
            };
            checked_plan(
                &chat,
                &profile,
                family,
                &task,
                &self.paths.home,
                Some(&candidate),
            )?
        } else {
            let (rights, rights_known) =
                super::super::to_terminal::profile_rights(family, &profile.command);
            TerminalPlan {
                base: String::new(),
                ask_each_time: false,
                permission_flags: String::new(),
                folder_settings: None,
                folder_files: Vec::new(),
                more_folder_files: None,
                needs_confirmation: true,
                session: task.session_id.clone(),
                generation: candidate.generation,
                settings_version: 0,
                used: true,
                plan: profile_hash(&profile),
                rights,
                rights_known,
                chosen_permission: None,
                current_permission: None,
                current_detail: None,
                carried_permission: None,
                uncarried_permission: None,
            }
        };
        // A previous approval of the same session cannot approve this pending turn.
        let data = serde_json::to_vec(&(
            &task.id,
            &candidate.launch_id,
            &candidate.thread_id,
            &candidate.turn_id,
            &plan.plan,
        ))
        .internal("describe Codex switch")?;
        plan.needs_confirmation = true;
        plan.base = plan.plan;
        plan.plan = format!("{:x}", Sha256::digest(data));
        Ok(plan)
    }
}
