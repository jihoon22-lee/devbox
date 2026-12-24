//! A turn of which lines were lost: its start or its end.

use super::{Messaged, Talk, tell};
use crate::adapter::rpc::wire::Line;
use crate::adapter::{Event, Step, TurnEnd};
use crate::model::text::{clean, sha256_hex};
use crate::model::{ChatItemBody, NoticeCode, NoticeLevel};

/// For a steer of a stopped turn that the tool may or may not have put into the conversation.
const UNSURE: &str =
    "이어 말한 지시가 전달됐는지 확인하지 못했습니다. 답에 반영되지 않았으면 다시 보내세요.";

/// What an answer is known by. The tool trims the one it gives as its last and may join its blocks
/// in another way, so space does not count.
fn mark(text: &str) -> String {
    let words: String = text.split_whitespace().collect();
    sha256_hex(words.as_bytes())
}

impl Talk {
    /// Whether this line belongs to a turn whose start never came.
    pub fn headless(&self, line: &Line<'_>) -> bool {
        let role = || line.read::<Messaged>().message.role;
        self.turn.is_none()
            && match line.kind.as_str() {
                "message_update" | "tool_execution_start" => true,
                "message_start" => matches!(role().as_str(), "user" | "assistant"),
                "message_end" => role() == "assistant",
                _ => false,
            }
    }

    /// Keeps the hash of an answer that was shown whole.
    pub(super) fn showed(&mut self, text: &str) {
        self.answered = Some(mark(&clean(text)));
    }

    /// Says of these steers that it is not known whether they arrived. They are not returned:
    /// sending one again could run it twice.
    pub fn unsure(&mut self, step: &mut Step, rest: Vec<String>) {
        if !rest.is_empty() {
            self.notice(step, NoticeLevel::Warning, NoticeCode::Tool, UNSURE);
            for instruction in rest {
                step.events.push(Event::Accepted { instruction });
            }
        }
    }

    /// Ends a turn whose end was lost. `last` is the text of the tool's last answer.
    /// `emptied`: nothing stands in the tool's queue any more, so what waited there is accepted
    /// before the end. `kept`: a command of the turn goes on in the background and stays open,
    /// so the end is not a quiet one.
    pub fn recover(&mut self, step: &mut Step, last: Option<&str>, emptied: bool, kept: bool) {
        let Some(stopping) = self.turn.as_ref().map(|turn| turn.stopping) else {
            return;
        };
        let text = last
            .map(clean)
            .filter(|text| !text.is_empty() && self.answered.as_ref() != Some(&mark(text)));
        if let Some(text) = text {
            self.answer_was(step, text);
        }
        self.accept_first(step);
        if stopping {
            let rest = self.handed.rest();
            self.unsure(step, rest);
        } else if emptied {
            for instruction in self.handed.rest() {
                step.events.push(Event::Accepted { instruction });
            }
        }
        let how = if stopping {
            TurnEnd::Interrupted
        } else if kept || self.failed.is_some() {
            self.outcome()
        } else {
            // It ended, and how was not heard.
            TurnEnd::Quiet
        };
        self.end(step, how);
    }

    /// Puts the whole answer into the one that was streaming, or into a new one.
    fn answer_was(&mut self, step: &mut Step, text: String) {
        self.showed(&text);
        let streaming = self.texts.iter().rev();
        let open = streaming
            .filter(|(_, streaming)| streaming.answer && streaming.key.is_some())
            .map(|(index, _)| *index)
            .next();
        let shown = open
            .and_then(|index| self.texts.remove(&index))
            .and_then(|streaming| streaming.key);
        self.accept_first(step);
        let (key, turn) = match shown {
            Some(key) => (key, self.turn_id()),
            None => self.next_key(),
        };
        let body = ChatItemBody::Answer {
            text,
            questions: Vec::new(),
        };
        tell(step, key, turn, false, body);
    }
}
