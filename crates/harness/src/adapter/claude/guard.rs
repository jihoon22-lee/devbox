//! The guard: a `ConfigChange` hook of ours that keeps what appears in the folder, and the
//! user's own changes, out of a conversation that is open. An open tool would otherwise read a
//! new settings file by itself, hooks and allow rules the user never saw included.

use super::{Phase, Session, wire};
use crate::adapter::{Step, WriteKind};
use crate::model::{NoticeCode, NoticeLevel};
use serde_json::{Value, json};

/// The callback id our `initialize` names.
pub(super) const CALLBACK: &str = "settings";
const KEPT_OUT: &str = "Claude Code의 설정이나 스킬이 바뀌었습니다. 이 대화는 다시 열 때까지 \
    바뀌기 전의 것을 씁니다.";

/// The `hooks` of the very first `initialize`; every later one sends `null` and leaves this in
/// force. `onFailure` keeps it closed when we answer late or not at all.
pub(super) fn hooks() -> Value {
    json!({"ConfigChange": [{"hookCallbackIds": [CALLBACK], "onFailure": "block"}]})
}

impl Session {
    /// `hook_callback` of our own: nothing that appeared after the opening is let in. The user's
    /// own change too, since letting it in would read all settings again.
    pub(super) fn keep_out(&mut self, step: &mut Step, request: &wire::HookCallback<'_>) {
        let line = json!({"type": "control_response", "response": {"subtype": "success",
            "request_id": request.request_id, "response": {"decision": "block"}}})
        .to_string();
        let again = line.clone();
        self.0
            .writes
            .push(step, WriteKind::Protocol { again }, line);
        let own = matches!(request.source, Some("user_settings" | "policy_settings"));
        if self.0.phase == Phase::Opened && !own && !self.0.kept_out_told {
            self.0.kept_out_told = true;
            self.notice(step, NoticeLevel::Info, NoticeCode::Tool, KEPT_OUT);
        }
    }
}
