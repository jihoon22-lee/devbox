use super::items::{Items, emit};
use super::shape::{self, array, ensure, field, id, opt_id, optional, text};
use super::*;
use ExternalEventKind as Kind;
use ExternalFault::{Protocol, TooLarge};
use std::collections::HashMap;

#[derive(PartialEq, Eq)]
enum Phase {
    Waiting,
    Open,
    Finished,
    Failed,
}

#[derive(PartialEq, Eq)]
enum Agent {
    Unannounced,
    Active,
    Closed,
}

pub(super) struct Stream {
    pub(super) snapshot: ExternalSnapshot,
    phase: Phase,
    items: Items,
    agents: HashMap<String, Agent>,
    steps: HashSet<(String, String)>,
    spans: HashMap<String, String>,
    suspended: HashSet<String>,
}

impl Stream {
    pub(super) fn new(snapshot: ExternalSnapshot) -> Self {
        Self {
            snapshot,
            phase: Phase::Waiting,
            items: Items::default(),
            agents: HashMap::new(),
            steps: HashSet::new(),
            spans: HashMap::new(),
            suspended: HashSet::new(),
        }
    }

    pub(super) fn started(&self) -> bool {
        self.phase != Phase::Waiting
    }

    pub(super) fn ended(&self) -> bool {
        matches!(self.phase, Phase::Finished | Phase::Failed)
    }

    pub(super) fn check_size(&self) -> Checked<()> {
        let bytes = serde_json::to_vec(&self.snapshot).map_err(|_| Protocol)?;
        if bytes.len() > MAX_SNAPSHOT {
            return Err(TooLarge);
        }
        Ok(())
    }

    pub(super) fn finish(self) -> Checked<ExternalSnapshot> {
        if !self.ended() {
            return Err(ExternalFault::Disconnected);
        }
        self.check_size()?;
        Ok(self.snapshot)
    }

    fn identity(&self, v: &Value) -> Checked<()> {
        ensure(
            self.snapshot.thread_id.as_deref() == Some(id(v, "threadId")?)
                && self.snapshot.run_id.as_deref() == Some(id(v, "runId")?),
        )
    }

    fn start(&mut self, v: &Value) -> Checked<()> {
        ensure(self.phase == Phase::Waiting)?;
        self.identity(v)?;
        optional(v, "protocolVersion")?;
        optional(v, "parentRunId")?;
        if let Some(input) = v.get("input") {
            shape::echo(input, id(v, "threadId")?, id(v, "runId")?)?;
        }
        self.phase = Phase::Open;
        self.snapshot.state = ExternalState::Working;
        Ok(())
    }

    fn error(&mut self, v: &Value) -> Checked<()> {
        // RUN_ERROR can also be the first event or revoke an earlier
        // RUN_FINISHED. Any open streams have been abandoned by the peer.
        ensure(self.phase != Phase::Failed)?;
        shape::usage(v)?;
        let message = text(v, "message")?;
        let code = optional(v, "code")?;
        emit(&mut self.snapshot, Kind::Error, None, code, message)?;
        self.snapshot.interrupts.clear();
        self.snapshot.state = ExternalState::Failed;
        self.phase = Phase::Failed;
        Ok(())
    }

    fn complete(&mut self, v: &Value) -> Checked<()> {
        self.identity(v)?;
        shape::usage(v)?;
        self.items.close_chunks(None);
        ensure(
            self.items.balanced(None)
                && self.steps.is_empty()
                && self.spans.is_empty()
                && !self.agents.values().any(|agent| *agent == Agent::Active),
        )?;
        let mut interrupts = Vec::new();
        let mut state = ExternalState::Completed;
        if let Some(outcome) = v.get("outcome") {
            match text(outcome, "type")? {
                "success" => {
                    ensure(outcome.get("interrupts").is_none())?;
                    if outcome.get("pendingToolCallIds").is_some() {
                        let pending = array(outcome, "pendingToolCallIds")?;
                        if !pending.is_empty() {
                            let open = self.items.pending(&self.snapshot);
                            ensure(
                                pending.len() == open.len()
                                    && pending
                                        .iter()
                                        .zip(open)
                                        .all(|(id, key)| id.as_str() == Some(key.as_str())),
                            )?;
                        }
                    }
                }
                "cancelled" => state = ExternalState::Canceled,
                "interrupt" => {
                    interrupts = prompts(outcome)?;
                    state = ExternalState::InputRequired;
                }
                _ => {
                    // A future outcome is stripped like an absent optional
                    // property. Make that loss visible without echoing it.
                    emit(
                        &mut self.snapshot,
                        Kind::System,
                        None,
                        None,
                        "지원하지 않는 종료 사유를 받았습니다. 원격 실행 상태를 확인하세요.",
                    )?;
                }
            }
        }
        ensure(
            self.suspended
                .iter()
                .all(|key| interrupts.iter().any(|p| &p.id == key)),
        )?;
        if let Some(result) = v.get("result") {
            ensure(!result.is_null())?;
            let text = render(result);
            if !self
                .snapshot
                .events
                .iter()
                .any(|e| e.kind == Kind::Answer && e.text == text)
            {
                emit(&mut self.snapshot, Kind::Answer, None, Some("result"), text)?;
            }
        }
        self.snapshot.interrupts = interrupts;
        self.snapshot.state = state;
        self.phase = Phase::Finished;
        self.check_size()
    }

    fn subagent(&mut self, ty: &str, event: &Value) -> Checked<()> {
        let key = id(event, "subagentRunId")?;
        if ty == "SUBAGENT_STARTED" {
            let name = text(event, "name")?;
            optional(event, "description")?;
            opt_id(event, "parentToolCallId")?;
            opt_id(event, "parentMessageId")?;
            if let Some(parent) = opt_id(event, "parentSubagentRunId")? {
                ensure(self.agents.get(parent) == Some(&Agent::Active))?;
            }
            ensure(!self.agents.contains_key(key))?;
            self.agents.insert(key.to_owned(), Agent::Active);
            emit(
                &mut self.snapshot,
                Kind::Progress,
                Some(key),
                Some(name),
                "하위 작업 시작",
            )?;
            return Ok(());
        }
        self.items.close_chunks(Some(key));
        ensure(
            self.agents.get(key) == Some(&Agent::Active)
                && self.items.balanced(Some(key))
                && !self.steps.iter().any(|(owner, _)| owner == key)
                && !self.spans.values().any(|owner| owner == key),
        )?;
        if ty == "SUBAGENT_ERROR" {
            emit(
                &mut self.snapshot,
                Kind::Error,
                Some(key),
                optional(event, "code")?,
                text(event, "message")?,
            )?;
        } else {
            let mut message = "하위 작업 종료";
            if let Some(outcome) = event.get("outcome") {
                match text(outcome, "type")? {
                    "success" => ensure(outcome.get("interruptIds").is_none())?,
                    "suspended" => {
                        message = "하위 작업 입력 대기";
                        if outcome.get("interruptIds").is_some() {
                            for value in array(outcome, "interruptIds")? {
                                let id = value.as_str().ok_or(Protocol)?;
                                ensure(valid_id(id))?;
                                self.suspended.insert(id.to_owned());
                            }
                        }
                    }
                    _ => {}
                }
            }
            let detail = match event.get("result") {
                Some(result) => {
                    ensure(!result.is_null())?;
                    render(result)
                }
                None => message.to_owned(),
            };
            emit(
                &mut self.snapshot,
                Kind::Progress,
                Some(key),
                Some(message),
                detail,
            )?;
        }
        self.agents.insert(key.to_owned(), Agent::Closed);
        Ok(())
    }

    fn step(&mut self, ty: &str, event: &Value, owner: &str) -> Checked<()> {
        let name = text(event, "stepName")?;
        let pair = (owner.to_owned(), name.to_owned());
        let detail = if ty == "STEP_STARTED" {
            ensure(self.steps.insert(pair))?;
            "시작"
        } else {
            ensure(self.steps.remove(&pair))?;
            "완료"
        };
        emit(&mut self.snapshot, Kind::Progress, None, Some(name), detail)?;
        Ok(())
    }

    fn other(&mut self, ty: &str, event: &Value, owner: &str) -> Checked<()> {
        let snapshot = &mut self.snapshot;
        match ty {
            "REASONING_START" => {
                let key = id(event, "messageId")?;
                ensure(
                    self.spans
                        .insert(key.to_owned(), owner.to_owned())
                        .is_none(),
                )?;
            }
            "REASONING_END" => {
                let key = id(event, "messageId")?;
                let source = self.spans.remove(key).ok_or(Protocol)?;
                ensure(owner.is_empty() || source == owner)?;
                self.items.close_chunks(Some(&source));
            }
            "REASONING_ENCRYPTED_VALUE" => {
                id(event, "entityId")?;
                ensure(matches!(text(event, "subtype")?, "message" | "tool-call"))?;
                text(event, "encryptedValue")?;
                shape::encrypted();
            }
            "STATE_SNAPSHOT" | "STATE_DELTA" => {
                let data = if ty == "STATE_SNAPSHOT" {
                    field(event, "snapshot")?.to_string()
                } else {
                    shape::patch(field(event, "delta")?)?
                };
                emit(snapshot, Kind::State, None, Some(ty), data)?;
            }
            "MESSAGES_SNAPSHOT" => {
                // History is a snapshot, not newly streamed messages. Keep
                // the validated text projection distinct from the live answer.
                let history = shape::messages(event)?;
                let data = serde_json::to_string(&history).map_err(|_| Protocol)?;
                emit(snapshot, Kind::State, None, Some(ty), data)?;
            }
            "ACTIVITY_SNAPSHOT" | "ACTIVITY_DELTA" => {
                let key = id(event, "messageId")?;
                let label = text(event, "activityType")?;
                let data = if ty == "ACTIVITY_SNAPSHOT" {
                    let value = field(event, "content")?;
                    ensure(
                        value.is_object() && event.get("replace").is_none_or(Value::is_boolean),
                    )?;
                    value.to_string()
                } else {
                    shape::patch(field(event, "patch")?)?
                };
                emit(snapshot, Kind::Progress, Some(key), Some(label), data)?;
            }
            "CUSTOM" => {
                let name = text(event, "name")?;
                let value = render(field(event, "value")?);
                let kind = if name == "plan" {
                    Kind::Plan
                } else {
                    Kind::Progress
                };
                emit(snapshot, kind, None, Some(name), value)?;
            }
            "RAW" => {
                field(event, "event")?;
                optional(event, "source")?;
            }
            _ => return Err(Protocol),
        }
        Ok(())
    }

    pub(super) fn accept(&mut self, data: &str) -> Checked<()> {
        let event = parse_json(data.as_bytes())?;
        let ty = text(&event, "type")?;
        shape::envelope(&event)?;
        match ty {
            "RUN_STARTED" => return self.start(&event),
            "RUN_ERROR" => return self.error(&event),
            _ => ensure(self.phase == Phase::Open)?,
        }
        match ty {
            "RUN_FINISHED" => return self.complete(&event),
            "SUBAGENT_STARTED" | "SUBAGENT_FINISHED" | "SUBAGENT_ERROR" => {
                return self.subagent(ty, &event);
            }
            "MESSAGES_SNAPSHOT" => {
                self.items.close_chunks(None);
                return self.other(ty, &event, "");
            }
            "TEXT_MESSAGE_START"
            | "TEXT_MESSAGE_END"
            | "TEXT_MESSAGE_CONTENT"
            | "TEXT_MESSAGE_CHUNK"
            | "TOOL_CALL_START"
            | "TOOL_CALL_ARGS"
            | "TOOL_CALL_END"
            | "TOOL_CALL_CHUNK"
            | "TOOL_CALL_RESULT"
            | "REASONING_MESSAGE_START"
            | "REASONING_MESSAGE_CONTENT"
            | "REASONING_MESSAGE_END"
            | "REASONING_MESSAGE_CHUNK"
            | "REASONING_START"
            | "REASONING_END"
            | "REASONING_ENCRYPTED_VALUE"
            | "STEP_STARTED"
            | "STEP_FINISHED"
            | "STATE_SNAPSHOT"
            | "STATE_DELTA"
            | "ACTIVITY_SNAPSHOT"
            | "ACTIVITY_DELTA"
            | "CUSTOM"
            | "RAW" => {}
            _ => return Ok(()),
        }
        let lane = opt_id(&event, "subagentRunId")?;
        if let Some(key) = lane {
            let state = self
                .agents
                .entry(key.to_owned())
                .or_insert(Agent::Unannounced);
            ensure(*state != Agent::Closed)?;
        }
        let owner = lane.unwrap_or_default();
        if ty.starts_with("TEXT_MESSAGE_")
            || ty.starts_with("TOOL_CALL_")
            || ty.starts_with("REASONING_MESSAGE_")
        {
            return self.items.apply(ty, &event, lane, &mut self.snapshot);
        }
        if !matches!(
            ty,
            "RAW"
                | "ACTIVITY_SNAPSHOT"
                | "ACTIVITY_DELTA"
                | "REASONING_ENCRYPTED_VALUE"
                | "REASONING_END"
        ) {
            self.items.close_chunks(Some(owner));
        }
        if matches!(ty, "STEP_STARTED" | "STEP_FINISHED") {
            self.step(ty, &event, owner)
        } else {
            self.other(ty, &event, owner)
        }
    }
}

fn render(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

fn prompts(outcome: &Value) -> Checked<Vec<ExternalInterrupt>> {
    let rows = array(outcome, "interrupts")?;
    ensure(!rows.is_empty())?;
    if rows.len() > MAX_INTERRUPTS {
        return Err(TooLarge);
    }
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for row in rows {
        let key = id(row, "id")?;
        let reason = text(row, "reason")?;
        ensure(seen.insert(key) && !reason.trim().is_empty())?;
        shape::metadata(row)?;
        let mut details = Vec::new();
        if let Some(prompt) = optional(row, "message")? {
            details.push(prompt.to_owned());
        }
        if let Some(agent) = opt_id(row, "subagentRunId")? {
            details.push(format!("하위 작업 {agent}"));
        }
        if let Some(tool) = opt_id(row, "toolCallId")? {
            details.push(format!("도구 호출 {tool}"));
        }
        if let Some(schema) = row.get("responseSchema") {
            ensure(schema.is_object())?;
            details.push(format!("응답 형식\n{schema}"));
        }
        result.push(ExternalInterrupt {
            id: key.to_owned(),
            reason: reason.to_owned(),
            detail: details.join("\n"),
            expires_at: optional(row, "expiresAt")?.map(str::to_owned),
        });
    }
    Ok(result)
}
