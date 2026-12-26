//! The settings files of the folder while the tool is open. A tool that reads them again
//! (`Tool::reads_folder_again`) runs what they say with the next thing it is given at the latest,
//! so they are looked at right before that. A tool that runs a new file as soon as it is there is
//! not kept from it: only what it is given waits. What is asked about them is in `chat/trust.rs`.

use super::{Actor, Ask, Sends, records::Answered};
use crate::{
    chat::{
        apply::Change,
        model::{ChatProcess, ChatRecord, UsedTrust},
        wire::CompactChat,
    },
    model::AgentsError,
    reserve::named_tool,
    service::{Result, now_ms},
};
use devbox_harness::adapter::{Input, Open, Write};
use std::sync::Arc;

/// What the open tool was opened with, when it reads the folder's files again.
fn reads_again(record: &ChatRecord) -> Option<&Open> {
    let open = record.open.as_ref();
    open.filter(|open| {
        record.process == ChatProcess::On
            && named_tool(&record.tool).is_some_and(|tool| tool.reads_folder_again(open))
    })
}

/// Whether the open tool may still have what files said that the user has not answered for, also
/// when they are gone again. It gets nothing more, and is to be opened again.
pub(super) fn keeps(record: &ChatRecord) -> bool {
    record.folder_held
        && reads_again(record).is_some()
        && named_tool(&record.tool).is_some_and(|tool| tool.keeps_folder())
}

/// Whether the user has answered with `used` for other files than the open tool was opened with or
/// may have taken: it is to be opened again.
pub(super) fn changed(record: &ChatRecord, used: &UsedTrust) -> bool {
    keeps(record) || reads_again(record).is_some_and(|open| !used.is_of(open))
}

impl Actor {
    /// Whether the open tool finds what it was opened with. What cannot be read is something
    /// else.
    pub(super) async fn finds_the_same(&mut self, open: &Open) -> bool {
        let Ok((chat, task)) = self.row().await else {
            return false;
        };
        if keeps(&chat.record) {
            return false;
        }
        let once = chat.record.generation_trust;
        let looked = self.svc.task_trust(
            (&task, &chat.record.tool),
            &open.folder,
            None,
            once.clone(),
            false,
            true,
        );
        let used = looked.await.and_then(|trust| Ok(trust.used()?));
        used.is_ok_and(|(used, checked)| used.is_of(open) && checked == once)
    }

    /// `writes` without the instructions the open tool must not get now. The adapter is told that
    /// these did not arrive, and [`Actor::holds_back`] that this is still to be stored.
    pub(super) async fn allowed(&mut self, writes: Vec<Write>) -> Vec<Write> {
        let Some(link) = &self.link else {
            return writes;
        };
        let instructs = |write: &Write| link.instructions.contains(&write.id);
        if !writes.iter().any(instructs) || !link.tool.reads_folder_again(&link.open) {
            return writes;
        }
        let (held, others) = writes.iter().cloned().partition::<Vec<_>, _>(instructs);
        let open = link.open.clone();
        if self.finds_the_same(&open).await {
            return writes;
        }
        let Some(link) = &mut self.link else {
            return writes;
        };
        let at_ms = now_ms();
        for write in held {
            link.instructions.remove(&write.id);
            let told = Input::NotWritten(write.id);
            if self.svc.step(&self.id, link, told, at_ms).is_err() {
                self.panicked().await;
                return Vec::new();
            }
        }
        link.changes.push(Change::FolderChanged { at_ms });
        link.held_back = true;
        others
    }

    /// Whether an instruction that is stored as sent was held back since this was asked last.
    pub(super) fn holds_back(&mut self) -> bool {
        let link = self.link.as_mut();
        link.is_some_and(|link| std::mem::take(&mut link.held_back))
    }

    /// `answer`, read once more by `read` when its instruction was held back.
    pub(super) async fn read_again<T: Send + 'static>(
        &mut self,
        read: Arc<Answered<T>>,
        generation: u32,
        answer: T,
    ) -> T {
        if !self.holds_back() {
            return answer;
        }
        let ask = Ask {
            delegated: None,
            act: Box::new(|_, _, _, _| Ok(None)),
            answer: read,
            sends: Sends::Nothing,
            generation,
            trust: None,
            ends: None,
        };
        match self.transact(true, Some(ask)).await {
            Ok(Some(answer)) => answer,
            Ok(None) => answer,
            // The instruction is stored: refused, the window would send it once more.
            Err(error) => {
                self.log_failure(&error);
                answer
            }
        }
    }

    /// Whether [계속] looks at the folder although nothing asks about it yet: the instruction it
    /// lets go would be held back.
    pub(super) fn looks_first(sends: Sends, record: &ChatRecord) -> bool {
        sends == Sends::Waiting && reads_again(record).is_some()
    }

    /// A compaction is a turn that nothing is stored of before it is written, so it is not held
    /// back but refused.
    pub(super) async fn compact(&mut self, request: CompactChat) -> Result<()> {
        let (chat, task) = self.row().await?;
        self.svc.chat_profile(&task, &chat.record.tool)?;
        let open = self.link.as_ref().filter(|link| {
            link.generation == request.generation && link.tool.reads_folder_again(&link.open)
        });
        let open = open.map(|link| link.open.clone());
        if let Some(open) = open
            && !self.finds_the_same(&open).await
        {
            let generation = request.generation;
            self.mark(generation, ChatRecord::hold_folder).await?;
            // Also with an answer: this tool was opened before it. Only without any file there is
            // nothing to ask about.
            self.trusted(None, true).await?;
            if keeps(&self.row().await?.0.record) {
                // It is opened again now, and the next try goes to the new one.
                let again = |record: &mut ChatRecord| record.folder_changed = true;
                self.mark(generation, again).await?;
                return Err(AgentsError::CompactUnavailable {}.into());
            }
        }
        self.asked(Ask::compact(request)).await
    }

    /// Stores `mark` in the record of this generation.
    async fn mark(&mut self, generation: u32, mark: fn(&mut ChatRecord)) -> Result<()> {
        self.asked(Ask {
            delegated: None,
            act: Box::new(move |_, chat, _, _| {
                mark(&mut chat.record);
                Ok(None)
            }),
            answer: Arc::new(|_, _| Ok(())),
            sends: Sends::Nothing,
            generation,
            trust: None,
            ends: None,
        })
        .await
    }
}
