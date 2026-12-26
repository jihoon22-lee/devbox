//! What an adapter's event does to the store.

use super::{Applying, TurnOver, chats, item};
use crate::chat::{conversation::features_of, model::*, queue, settings};
use crate::{model::Tokens, state::AgentState};
use devbox_harness::{
    adapter::{ChatCommand, Conversation, Event, ItemUpdate, TurnBy, TurnEnd},
    model::{ChatItemBody, ItemStatus, NoticeCode, NoticeLevel, ReportedSettings, RequestState},
};

/// The lists are written with every change of the record, so they are bounded.
const MAX_COMMANDS: usize = 500;
const MAX_MODELS: usize = 500;
const MAX_DESCRIPTION: usize = 200;
const MAX_COMMAND_NAME: usize = 256;
const MAX_WORK: usize = 200;
const MAX_WORK_COMMAND: usize = 4 * 1024;

impl Applying<'_, '_> {
    pub(super) fn event(&mut self, at_ms: i64, event: Event) -> rusqlite::Result<()> {
        match event {
            Event::Opened {
                conversation,
                version,
                replaced,
            } => self.opened(at_ms, conversation, version, replaced)?,
            Event::OpenFailed(why) => {
                let record = &mut self.chat.record;
                record.waits_tool = false;
                if record.failure.is_none() {
                    let again = record.trust.is_some() && record.trust == record.unfound;
                    let mut failure = ChatFailure::Open { why };
                    if again && failure.unshown() {
                        failure = ChatFailure::not_found();
                        self.chat.record.not_found = true;
                    }
                    self.fail(at_ms, failure);
                }
            }
            Event::OpenWaits => self.chat.record.waits_tool = true,
            Event::Reported(said) => self.reported(at_ms, said),
            Event::Tokens(tokens) => {
                self.chat.record.tokens = Some(tokens);
                self.task.tokens = Some(Tokens {
                    input: tokens.input,
                    output: tokens.output,
                    cache_read: tokens.cache_read,
                    cache_write: tokens.cache_write,
                });
            }
            Event::TurnStarted { turn, by, quiet } => self.turn_started(at_ms, turn, by, quiet)?,
            Event::TurnEnded { turn, end } => self.turn_ended(at_ms, turn, end)?,
            Event::Accepted { instruction } => self.accept(at_ms, &instruction, false)?,
            Event::Finished { instruction } => self.accept(at_ms, &instruction, true)?,
            Event::Refused {
                instruction,
                message,
            } => {
                let reason = Some(item::bounded(&message));
                self.give_back(at_ms, &instruction, InstructionState::Refused, reason)?;
            }
            Event::Returned { instruction } => {
                self.give_back(at_ms, &instruction, InstructionState::Queued, None)?;
            }
            Event::Waiting { instruction } => self.waiting(&instruction)?,
            Event::Unconfirmed { instruction } => {
                if let Some((of, row)) = chats::instruction(self.tx, &instruction)?
                    && of == self.chat.id
                    && row.state == InstructionState::Sending
                {
                    item::move_instruction(
                        self.tx,
                        self.chat,
                        &instruction,
                        InstructionState::Unknown,
                        None,
                        at_ms,
                    )?;
                }
            }
            Event::Commands(commands) => self.commands(commands),
            Event::Item(update) => self.item(at_ms, update)?,
            Event::Closed { key, status } => self.close(&key, status, false)?,
            Event::RequestClosed { request } => {
                self.close(&request, ItemStatus::Stopped, true)?;
            }
            Event::AnswerFailed { request } => self.answer_failed(at_ms, &request, false)?,
            Event::InterruptFailed { turn } => self.interrupt_failed(at_ms, turn, false)?,
            Event::CardStopFailed { turn, request } => {
                self.stop_answer_failed(at_ms, turn, &request)?
            }
            Event::Work(work) => {
                self.chat.record.work = work.map(|mut work| {
                    work.retain(|one| one.id.len() <= MAX_COMMAND_NAME);
                    work.truncate(MAX_WORK);
                    for one in &mut work {
                        let end = one.command.floor_char_boundary(MAX_WORK_COMMAND);
                        one.command.truncate(end);
                    }
                    work
                });
            }
            Event::SettingRefused { key, message } => {
                let message = item::bounded(&message);
                settings::refused(&mut self.chat.record, key, message, at_ms);
            }
            Event::Chose { key, value } => {
                settings::chose(&mut self.chat.record, key, value, at_ms)
            }
            Event::Context { used, size } => {
                let context = self.chat.record.context.get_or_insert_default();
                context.used = used;
                context.size = size.or(context.size);
            }
            Event::Features(features) => {
                self.chat.record.features = Some(features);
                self.lists_work();
            }
            Event::Models(mut models) => {
                models.truncate(MAX_MODELS);
                self.chat.record.models = Some(models);
            }
            Event::CompactFailed { message } => {
                if self.chat.record.compacting.take().is_some() {
                    let turn = self.open_turn();
                    let code = NoticeCode::CompactFailed;
                    self.notice(at_ms, turn, NoticeLevel::Error, code, &message)?;
                }
            }
            Event::Delegates(on) => crate::chat::asker::registered(&mut self.chat.record, on),
            // These arrive as numbered entries or text.
            Event::Append { .. } | Event::Asked(_) | Event::AskOver { .. } | Event::Told { .. } => {
            }
        }
        Ok(())
    }

    fn opened(
        &mut self,
        at_ms: i64,
        id: String,
        version: Option<String>,
        replaced: bool,
    ) -> rusqlite::Result<()> {
        let record = &mut self.chat.record;
        // Also from `Unknown`: an opening replayed after a panic still names the conversation.
        if record.process == ChatProcess::Off {
            return Ok(());
        }
        let warning =
            crate::delegation::opening::opened(self.tx, self.chat, &id, version.as_deref())?;
        let record = &mut self.chat.record;
        let unused = record
            .open
            .as_ref()
            .is_some_and(|open| open.delegate.is_some())
            && record.conversation.as_ref().is_some_and(|old| !old.used);
        // What `Tool::recall` found for this opening counts too.
        let recalled = record
            .open
            .as_ref()
            .and_then(|open| open.conversation.as_ref());
        let used = [record.conversation.as_ref(), recalled]
            .into_iter()
            .flatten()
            .any(|earlier| earlier.id == id && earlier.used);
        record.conversation = Some(Conversation { id, used });
        record.version = version;
        record.opened_ms.get_or_insert(at_ms);
        record.process = ChatProcess::On;
        record.from_terminal = false;
        record.waits_tool = false;
        record.idle_stopped = false;
        record.idle_stop_told = false;
        settings::opened(record, at_ms);
        self.lists_work();
        if replaced {
            queue::pause(self.tx, self.chat, PauseReason::Replaced)?;
            if !unused && warning.is_none() {
                let code = NoticeCode::NewConversation;
                self.notice(at_ms, None, NoticeLevel::Info, code, "")?;
            }
        }
        if let Some((code, text)) = warning {
            self.notice(at_ms, None, NoticeLevel::Warning, code, text)?;
        }
        Ok(())
    }

    /// The list of an open tool that tells of its background work starts empty.
    fn lists_work(&mut self) {
        let record = &mut self.chat.record;
        if record.process == ChatProcess::On && features_of(record).work {
            record.work.get_or_insert_default();
        }
    }

    fn reported(&mut self, at_ms: i64, said: ReportedSettings) {
        settings::reported(&mut self.chat.record, &said, at_ms);
        let reported = &mut self.chat.record.reported;
        reported.model = said.model.or(reported.model.take());
        reported.effort = said.effort.or(reported.effort.take());
        reported.permission = said.permission.or(reported.permission.take());
    }

    fn turn_started(
        &mut self,
        at_ms: i64,
        id: String,
        by: TurnBy,
        quiet: bool,
    ) -> rusqlite::Result<()> {
        if self.open_turn().as_ref() == Some(&id) {
            return Ok(());
        }
        // A stop while sending belongs to the first turn that opens.
        if self.chat.record.turn.is_some() {
            crate::delegation::calls::end_turn(
                self.tx,
                self.chat,
                crate::delegation::calls::Why::NoTurn,
            )?;
            self.stop_over()?;
        }
        if by == TurnBy::User {
            crate::delegation::calls::opened_turn(self.tx, self.chat, &id)?;
            self.chat.record.lost_turn = false;
        } else if self.chat.record.awaiting_turn.is_some() {
            crate::delegation::calls::end_turn(
                self.tx,
                self.chat,
                crate::delegation::calls::Why::NoTurn,
            )?;
        }
        self.chat.record.child_answer = None;
        if !quiet {
            self.chat.record.last_child_turn = None;
            self.chat.record.child_not_sent = None;
        }
        let turn = OpenTurn {
            id: id.clone(),
            by,
            quiet,
            started_ms: at_ms,
        };
        if let Some(before) = self.chat.record.turn.replace(turn) {
            self.compacted(&before);
        }
        // A quiet turn never takes away what a turn of the user left.
        if !quiet {
            self.task.attention = None;
        }
        // A turn that starts and ends in one batch must leave what two batches leave.
        if self.task.state == AgentState::Review {
            self.task.state = AgentState::Running;
        }
        // A quiet turn tells nothing, so it does not take the place of the one that does.
        if !quiet {
            self.ended = None;
        }
        match by {
            TurnBy::User => {
                self.chat.record.turned = self.chat.record.sends;
                if let Some(instruction) = self.chat.record.awaiting_turn.take() {
                    item::set_turn(self.tx, self.chat, &item::user_key(&instruction), id)?;
                }
            }
            TurnBy::Tool if !quiet => {
                let code = NoticeCode::StartedByTool;
                self.notice(at_ms, Some(id), NoticeLevel::Info, code, "")?;
            }
            TurnBy::Tool => {}
        }
        Ok(())
    }

    pub(super) fn turn_ended(
        &mut self,
        at_ms: i64,
        id: String,
        end: TurnEnd,
    ) -> rusqlite::Result<()> {
        let Some(open) = self.chat.record.turn.take_if(|open| open.id == id) else {
            return Ok(());
        };
        crate::delegation::calls::end_turn(
            self.tx,
            self.chat,
            crate::delegation::calls::Why::NoTurn,
        )?;
        if !open.quiet && self.task.delegated_by.is_some() {
            crate::delegation::news::ended(self.tx, self.task, self.chat, &id, &end, at_ms)?;
        }
        self.compacted(&open);
        for row in chats::open_requests(self.tx, &self.chat.id)? {
            if row.stored.turn.as_ref() == Some(&id) {
                item::close(self.tx, self.chat, row, ItemStatus::Stopped, true)?;
            }
        }
        if matches!(end, TurnEnd::Interrupted) {
            self.chat.record.stopped = self.chat.record.sends;
        }
        // Before the reason of the end: a stopped turn holds the queue as stopped, however it
        // ended.
        self.stop_over()?;
        let turn = Some(id.clone());
        match &end {
            TurnEnd::Failed { message, .. } => {
                let code = NoticeCode::TurnFailed;
                self.notice(at_ms, turn, NoticeLevel::Error, code, message)?;
            }
            TurnEnd::Quiet => {
                let code = NoticeCode::EndedQuietly;
                self.notice(at_ms, turn, NoticeLevel::Info, code, "")?;
            }
            // A quiet turn is a compaction, whose own row already says so.
            TurnEnd::Interrupted if !open.quiet => {
                let code = NoticeCode::TurnStopped;
                self.notice(at_ms, turn, NoticeLevel::Info, code, "")?;
            }
            TurnEnd::Interrupted => {}
            TurnEnd::Completed => {
                if let Some(version) = &self.chat.record.version {
                    chats::tool_worked(self.tx, &self.chat.record.tool, version, at_ms)?;
                }
            }
        }
        item::unconfirm_sending(self.tx, self.chat, at_ms, false)?;
        match end {
            TurnEnd::Interrupted => {
                queue::pause(self.tx, self.chat, PauseReason::Interrupted)?;
            }
            TurnEnd::Failed { .. } => queue::pause(self.tx, self.chat, PauseReason::Failed)?,
            TurnEnd::Completed | TurnEnd::Quiet => {}
        }
        self.quiet_over |= open.quiet;
        if !open.quiet {
            self.ended = Some(TurnOver {
                turn: id,
                end,
                at_ms,
                held_back: false,
            });
        }
        Ok(())
    }

    /// The compaction that was asked for is over with its turn. One the tool makes by itself is
    /// not a turn of the user.
    fn compacted(&mut self, over: &OpenTurn) {
        if over.quiet && over.by == TurnBy::User {
            self.chat.record.compacting = None;
        }
    }

    /// The turn that a stop was sent for is over. What was reserved meanwhile waits.
    fn stop_over(&mut self) -> rusqlite::Result<()> {
        if self.chat.record.stopping.is_some() {
            self.chat.record.stopped = self.chat.record.sends;
            queue::pause(self.tx, self.chat, PauseReason::Interrupted)?;
        }
        self.chat.record.clear_stop();
        Ok(())
    }

    /// The answer did not arrive: the request is open again and told again.
    pub(super) fn answer_failed(
        &mut self,
        at_ms: i64,
        key: &str,
        unwritten: bool,
    ) -> rusqlite::Result<()> {
        let Some(mut row) = chats::item(self.tx, &self.chat.id, key)?.filter(|row| row.open) else {
            return Ok(());
        };
        let ChatItemBody::Request(request) = &mut row.stored.item else {
            return Ok(());
        };
        let RequestState::Answering { answer } = &request.state else {
            return Ok(());
        };
        // An unavailable refusal cannot count as an answer or loop on the same card.
        if row.stored.turn.is_none()
            && request.refused_by(answer)
            && crate::delegation::stop::pending(self.tx, &self.chat.id)?
        {
            // A crash before the refusal went out leaves a live question. Keep it
            // non-actionable until the tool closes it or its stop deadline expires.
            if unwritten {
                return Ok(());
            }
            return item::close(self.tx, self.chat, row, ItemStatus::Stopped, false);
        }
        // Only the stop that went with this answer is taken back.
        self.chat.record.stop_answers.retain(|of| of != key);
        self.chat.record.settle_stop();
        request.state = RequestState::Open;
        chats::put_item(self.tx, self.chat, key, true, &row.stored)?;
        self.asked.push((key.to_owned(), at_ms));
        Ok(())
    }

    /// The instruction is in the conversation. `finished`: it is done without a turn.
    fn accept(&mut self, at_ms: i64, id: &str, finished: bool) -> rusqlite::Result<()> {
        if finished
            && self
                .chat
                .record
                .awaiting_turn
                .take_if(|waiting| waiting == id)
                .is_some()
            && self.chat.record.turn.is_none()
        {
            crate::delegation::calls::end_turn(
                self.tx,
                self.chat,
                crate::delegation::calls::Why::NoTurn,
            )?;
        }
        let Some((before, stored)) = item::move_instruction(
            self.tx,
            self.chat,
            id,
            InstructionState::Accepted,
            None,
            at_ms,
        )?
        else {
            return Ok(());
        };
        queue::end_empty_stop(self.tx, self.chat)?;
        if let Some(conversation) = &mut self.chat.record.conversation {
            conversation.used = true;
        }
        // One of an earlier generation says nothing about the tool that is open now.
        if let Some(stored) = &stored
            && let Some((generation, carried)) = &stored.sent_with
            && *generation == self.chat.generation
        {
            self.chat.record.carried = Some(carried.clone());
        }
        let turn = self.open_turn();
        let comes = match before {
            InstructionState::Sending => true,
            InstructionState::Unknown => self.turn_to_come(id)?,
            _ => false,
        };
        if !finished && comes && turn.is_none() {
            self.chat.record.lost_turn = false;
            self.chat.record.awaiting_turn = Some(id.to_owned());
        }
        if let Some(stored) = stored {
            item::user(self.tx, self.chat, id, stored.content, at_ms, turn)?;
        }
        Ok(())
    }

    /// Whether the turn of an instruction that was taken for unconfirmed is still to come. It
    /// is not for one found in the tool's history, or when a turn of the user started after it
    /// was sent.
    fn turn_to_come(&self, id: &str) -> rusqlite::Result<bool> {
        let record = &self.chat.record;
        let found = record
            .open
            .as_ref()
            .is_some_and(|open| open.unsettled.iter().any(|one| one == id));
        let sent = chats::instruction(self.tx, id)?.map(|(_, row)| queue::sent_number(&row));
        Ok(!found && sent.is_some_and(|sent| sent > record.turned))
    }

    /// The instruction did not run.
    fn give_back(
        &mut self,
        at_ms: i64,
        id: &str,
        state: InstructionState,
        reason: Option<String>,
    ) -> rusqlite::Result<()> {
        // A late word changes nothing that was withdrawn or accepted: it could run twice.
        let on_its_way = chats::instruction(self.tx, id)?.filter(|(_, row)| {
            matches!(
                row.state,
                InstructionState::Sending | InstructionState::Unknown
            )
        });
        if let Some((_, row)) = on_its_way {
            // A refusal of one the tool kept over the stop is for the tool's own reason.
            let held = row.stored.as_ref().is_some_and(|stored| stored.in_tool);
            if queue::sent_number(&row) > self.chat.record.stopped
                || (held && state == InstructionState::Refused)
            {
                self.not_sent = Some((reason.clone(), at_ms));
            }
            item::move_instruction(self.tx, self.chat, id, state, reason, at_ms)?;
            queue::stop(&mut self.chat.record, PauseReason::Returned);
        }
        Ok(())
    }

    /// The tool holds it in its own line and reads it in a later turn.
    fn waiting(&mut self, id: &str) -> rusqlite::Result<()> {
        let Some((of, mut row)) = chats::instruction(self.tx, id)? else {
            return Ok(());
        };
        // Also one a turn's end made `Unknown`: the word may follow that end.
        let on_its_way = matches!(
            row.state,
            InstructionState::Sending | InstructionState::Unknown
        );
        if of == self.chat.id && on_its_way {
            row.state = InstructionState::Sending;
            if let Some(stored) = &mut row.stored {
                stored.in_tool = true;
            }
            chats::put_instruction(self.tx, self.chat, &row)?;
        }
        Ok(())
    }

    fn commands(&mut self, mut commands: Vec<ChatCommand>) {
        commands.retain(|command| command.name.len() <= MAX_COMMAND_NAME);
        commands.truncate(MAX_COMMANDS);
        for command in &mut commands {
            if let Some((end, _)) = command.description.char_indices().nth(MAX_DESCRIPTION) {
                command.description.truncate(end);
            }
        }
        self.chat.record.commands = Some(commands);
    }

    fn item(&mut self, at_ms: i64, update: ItemUpdate) -> rusqlite::Result<()> {
        let earlier = chats::item(self.tx, &self.chat.id, &update.key)?;
        let mut body = update.body;
        body.bound();
        if self.task.delegated_by.is_some()
            && matches!(body, ChatItemBody::Answer { .. })
            && let Some(turn) = update.turn.as_deref()
        {
            let generation = self.chat.generation;
            if let Some(open) = self
                .chat
                .record
                .turn
                .as_ref()
                .filter(|open| open.id == turn)
            {
                if !open.quiet {
                    let selected = &mut self.chat.record.child_answer;
                    let later = match selected.as_ref() {
                        Some(key) if key != &update.key => crate::delegation::news::later_answer(
                            self.tx,
                            &self.chat.id,
                            key,
                            &update.key,
                        )?,
                        _ => false,
                    };
                    if !later {
                        *selected = Some(update.key.clone());
                    }
                }
            } else if earlier.as_ref().is_none_or(|old| {
                old.stored.generation != generation
                    || old.stored.turn != update.turn
                    || old.stored.item != body
            }) {
                crate::delegation::news::recovered(
                    self.tx,
                    self.chat,
                    generation,
                    turn,
                    &update.key,
                )?;
            }
        }
        // A request told again changes what is asked, not what became of it.
        if let (Some(row), ChatItemBody::Request(request)) = (&earlier, &mut body)
            && let ChatItemBody::Request(before) = &row.stored.item
        {
            // A closed one stays as the user last saw it.
            if !row.open {
                return Ok(());
            }
            request.state = before.state.clone();
        }
        let was_asking = earlier
            .as_ref()
            .is_some_and(|row| row.open && item::is_asking(&row.stored.item));
        if update.open && item::is_asking(&body) && !was_asking {
            self.asked.push((update.key.clone(), at_ms));
        }
        item::put(
            self.tx,
            self.chat,
            &update.key,
            update.open,
            at_ms,
            update.turn,
            body,
        )?;
        Ok(())
    }

    fn close(&mut self, key: &str, status: ItemStatus, answered: bool) -> rusqlite::Result<()> {
        if let Some(row) = chats::item(self.tx, &self.chat.id, key)?.filter(|row| row.open) {
            item::close(self.tx, self.chat, row, status, answered)?;
        }
        Ok(())
    }
}
