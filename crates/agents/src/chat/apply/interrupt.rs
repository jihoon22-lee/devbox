//! Keep a failed card stop separate from an explicit interrupt on the same turn.
use super::Applying;
use crate::chat::model::InterruptDelivery;
use devbox_harness::model::{NoticeCode, NoticeLevel};

impl Applying<'_, '_> {
    /// A card's stop and a separate interrupt can be in flight together.
    pub(super) fn stop_answer_failed(
        &mut self,
        at_ms: i64,
        turn: String,
        request: &str,
    ) -> rusqlite::Result<()> {
        if self.open_turn().as_ref() != Some(&turn) {
            return Ok(());
        }
        let record = &mut self.chat.record;
        record.stop_answers.retain(|id| id != request);
        record.settle_stop();
        self.notice(
            at_ms,
            Some(turn),
            NoticeLevel::Warning,
            NoticeCode::InterruptFailed,
            "",
        )
    }

    /// One that crossed the end of its turn says nothing.
    pub(super) fn interrupt_failed(
        &mut self,
        at_ms: i64,
        turn: String,
        unwritten: bool,
    ) -> rusqlite::Result<()> {
        if self.open_turn().as_ref() != Some(&turn) {
            return Ok(());
        }
        let record = &mut self.chat.record;
        let sent = std::mem::take(&mut record.interrupting);
        if unwritten && sent && record.interrupt_delivery.is_none() {
            // Keep the original stop. The actor gives this turn one more interrupt.
            record.interrupt_delivery = Some(InterruptDelivery::Retried);
            return Ok(());
        }
        if sent {
            record.interrupt_delivery = Some(InterruptDelivery::Failed);
            record.settle_stop();
        }
        let code = NoticeCode::InterruptFailed;
        self.notice(at_ms, Some(turn), NoticeLevel::Warning, code, "")
    }
}
