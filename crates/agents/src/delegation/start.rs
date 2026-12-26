//! Inspect outside the write. Take a seat for this call, then use the same
//! project or folder admission and reservation as a start from the app.
use super::{
    INSTRUCTION, PairPlace, Recheck,
    seats::{self, Caller, No, Seat},
    store::StoredPair,
};
use crate::{
    AgentMode, AgentsError, AgentsService, StartAgentTask, StartTarget,
    chat::{ChatWrite, fault::Fault},
    reserve::Reservation,
    service::Result,
    start_task::{Start, content_hash},
};
use devbox_protocol::{Fail, Internal};
use std::sync::Arc;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Started {
    pub number: u32,
    pub task: String,
    pub reply: String,
}

pub(crate) fn framed(instruction: &str) -> std::result::Result<String, No> {
    if instruction.len() > INSTRUCTION {
        return Err(No::Failed(format!(
            "The instruction is {} bytes; the limit is {INSTRUCTION}. Write the long part to a file in the shared folder or shorten it.",
            instruction.len()
        )));
    }
    if instruction.trim().is_empty() {
        return Err(No::Failed("The instruction is empty.".into()));
    }
    if crate::limits::pasted(instruction).is_err() || instruction.contains('\r') {
        return Err(No::Failed(
            "The instruction contains control characters.".into(),
        ));
    }
    Ok(format!(
        "Another coding agent of the same user gives you this task through Devbox. Its instruction:\n\n{instruction}"
    ))
}

impl AgentsService {
    pub(crate) async fn start_child(
        self: &Arc<Self>,
        from: &Caller,
        pair: &str,
        instruction: &str,
    ) -> Result<std::result::Result<Started, No>> {
        if !self.delegation_available {
            return Ok(Err(No::Off));
        }
        let prompt = match framed(instruction) {
            Ok(text) => text,
            Err(no) => return Ok(Err(no)),
        };
        let parent = from.parent.clone();
        let id = pair.to_owned();
        let read = self
            .db
            .read(move |tx| seats::target(tx, &parent, &id))
            .await
            .internal("read delegated target")?;
        let (_, target) = match read {
            Ok(found) => found,
            Err(no) => return Ok(Err(no)),
        };
        if let Some(reason) = self.recheck(&target).await {
            return Ok(Err(No::Confirm(reason)));
        }
        let agent = super::text::agent(
            crate::profile::resolve(&self.profiles, &target.pair.profile)
                .and_then(|profile| crate::profile::chat_family(&profile)),
        );
        let caller = from.clone();
        let checked = target.clone();
        let held = self
            .chat_write(&from.parent, from.generation, move |tx, chat, _| {
                let id = &checked.pair.id;
                let current =
                    seats::target(tx, &caller.parent, id).internal("read confirmed target")?;
                if let Ok((_, current)) = current
                    && current != checked
                {
                    return Ok(Err(No::Confirm(Recheck::Settings)));
                }
                let held = seats::hold(tx, chat, &caller, id).internal("hold delegated seat")?;
                if let Ok(seat) = &held {
                    tx.execute(
                        "UPDATE agents_children SET body=json_set(body,'$.agent',?2,'$.sinceMs',?3)
                         WHERE request=?1",
                        rusqlite::params![seat.request, agent, crate::service::now_ms()],
                    )
                    .internal("name delegated tool")?;
                }
                Ok(held)
            })
            .await?;
        let seat = match held {
            ChatWrite::Done(Ok(seat)) => seat,
            ChatWrite::Done(Err(no)) => return Ok(Err(no)),
            ChatWrite::Over => return Ok(Err(No::Off)),
            _ => return Ok(Err(No::NoTurn)),
        };
        self.at(Fault::SeatHeld).await;
        let number = seat.number;
        let reply = super::text::started(number, &target.pair.name, agent);
        let result = self.admit_child(seat, target, instruction, prompt).await;
        if let Ok(Ok(task)) = result {
            self.at(Fault::SeatBound).await;
            return Ok(Ok(Started {
                number,
                task: task.id,
                reply,
            }));
        }
        self.return_seat(from, number).await?;
        match result {
            Ok(Err(no)) => Ok(Err(no)),
            Err(Fail::Domain(AgentsError::FolderTrust { .. })) => {
                Ok(Err(No::Confirm(Recheck::Settings)))
            }
            Err(Fail::Domain(error)) => Ok(Err(No::Failed(super::text::start_failure(&error)))),
            Err(error) => Err(error),
            Ok(Ok(_)) => unreachable!(),
        }
    }

    async fn return_seat(&self, from: &Caller, number: u32) -> Result<()> {
        let result = self
            .chat_write(&from.parent, from.generation, move |tx, chat, _| {
                let count = seats::give_back(tx, &chat.id, Some(number))
                    .internal("return delegated seat")?;
                chat.record.announce = count > 0;
                Ok(())
            })
            .await?;
        // An ended or replaced generation cannot make a chat write. Its held
        // charge still belongs to this exact parent and number.
        if !matches!(result, ChatWrite::Done(())) {
            let parent = from.parent.clone();
            let hub = self.hub.clone();
            let _ = self
                .db
                .write_checked_with_commit(
                    move |tx| {
                        if seats::give_back(tx, &parent, Some(number))? == 0 {
                            return Ok(Err(()));
                        }
                        let live = crate::store::get(tx, &parent)?.is_some_and(|task| {
                            task.state != crate::state::AgentState::Closed
                                && task.mode == AgentMode::Chat
                                && !task.was_chat
                        });
                        Ok(Ok(live.then_some(parent)))
                    },
                    move |parent, rev| {
                        if let Some(id) = parent {
                            crate::events::changed_id(&hub, id, rev);
                        }
                    },
                )
                .await
                .internal("return expired seat")?;
        }
        Ok(())
    }

    async fn admit_child(
        self: &Arc<Self>,
        seat: Seat,
        target: StoredPair,
        instruction: &str,
        prompt: String,
    ) -> Result<Reservation> {
        let pair = target.pair;
        let profile = crate::profile::resolve(&self.profiles, &pair.profile)
            .ok_or(AgentsError::InvalidInput)?;
        let title = crate::title::auto_title(
            instruction,
            &profile.label,
            chrono::Local::now().naive_local(),
        );
        let request = StartAgentTask {
            request_id: seat.request.clone(),
            target: match pair.place {
                PairPlace::Project {
                    project_id,
                    base_branch,
                } => StartTarget::Worktree {
                    project_id,
                    base_branch: Some(base_branch),
                    branch: None,
                },
                PairPlace::Folder { path } => StartTarget::Directory {
                    path,
                    project_id: None,
                },
            },
            title: Some(title),
            profile: pair.profile,
            prompt,
            mode: AgentMode::Chat,
            handover: false,
            confirm_folder_settings: false,
            settings: Some(pair.settings),
            trust: None,
            delegation: None,
        };
        let hash = content_hash(&request)?;
        let start = Start {
            title: request.title,
            prompt: request.prompt,
            profile_id: request.profile,
            chat: request.settings,
            handover: false,
            trust: None,
            delegation: None,
            request: (request.request_id, hash),
            carried: None,
        };
        let seat = Some((seat, target.seen));
        match request.target {
            StartTarget::Worktree {
                project_id,
                base_branch,
                branch,
            } => {
                self.project_start(start, project_id, Some((base_branch, branch)), seat)
                    .await
            }
            StartTarget::Directory { path, project_id } => {
                self.folder_start(start, Some(path), project_id, seat).await
            }
            _ => unreachable!(),
        }
    }
}
