use super::channel::CHANNEL;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Navigation {
    pub sequence: u64,
    #[serde(flatten)]
    pub target: NavigationTarget,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "to", content = "search")]
pub enum NavigationTarget {
    #[serde(rename = "/agents")]
    Agents(AgentSearch),
    #[serde(rename = "/runs")]
    Runs(RunSearch),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSearch {
    pub id: String,
    pub view: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunSearch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    /// `personal`, for a run without a project; exactly one of the two says whose run it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
}
impl RunSearch {
    fn valid(&self) -> bool {
        let owned = match (&self.project_id, &self.owner) {
            (Some(id), None) => !id.trim().is_empty(),
            (None, Some(owner)) => owner == "personal",
            _ => false,
        };
        owned
            && self.run_id.as_ref().is_none_or(|id| !id.trim().is_empty())
            && self.task.as_ref().is_none_or(|id| !id.trim().is_empty())
            && (self.run_id.is_some() || self.task.is_some())
    }
}
#[derive(Default)]
pub struct PendingNavigation {
    sequence: u64,
    pending: Option<Navigation>,
}
fn encode(value: &str) -> String {
    use std::fmt::Write;
    let mut output = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            output.push(char::from(byte));
        } else {
            let _ = write!(output, "%{byte:02X}");
        }
    }
    output
}
fn decode(value: &str) -> Option<String> {
    let mut output = Vec::new();
    let mut bytes = value.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            output.push((high * 16 + low) as u8);
        } else if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            output.push(byte);
        } else {
            return None;
        }
    }
    String::from_utf8(output).ok()
}
#[cfg(any(windows, test))]
pub fn agent_uri(id: &str) -> Option<String> {
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return None;
    }
    Some(format!("{}://agents/{id}", CHANNEL.config().protocol))
}
pub fn run_uri(search: &RunSearch) -> Option<String> {
    if !search.valid() {
        return None;
    }
    let query: Vec<String> = [
        ("projectId", &search.project_id),
        ("owner", &search.owner),
        ("runId", &search.run_id),
        ("task", &search.task),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some(format!("{key}={}", encode(value.as_deref()?))))
    .collect();
    Some(format!(
        "{}://runs?{}",
        CHANNEL.config().protocol,
        query.join("&")
    ))
}
pub fn route_for(uri: &str) -> Option<NavigationTarget> {
    let uri = uri
        .strip_prefix(CHANNEL.config().protocol)?
        .strip_prefix("://")?;
    if let Some(id) = uri.strip_prefix("agents/") {
        if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return None;
        }
        return Some(NavigationTarget::Agents(AgentSearch {
            id: id.into(),
            view: "list".into(),
        }));
    }
    let query = uri.strip_prefix("runs?")?;
    let mut project_id = None;
    let mut owner = None;
    let mut run_id = None;
    let mut task = None;
    for part in query.split('&') {
        let (key, value) = part.split_once('=')?;
        let slot = match key {
            "projectId" => &mut project_id,
            "owner" => &mut owner,
            "runId" => &mut run_id,
            "task" => &mut task,
            _ => return None,
        };
        if slot.is_some() {
            return None;
        }
        *slot = Some(decode(value)?);
    }
    let search = RunSearch {
        project_id,
        owner,
        run_id,
        task,
    };
    search.valid().then_some(NavigationTarget::Runs(search))
}
impl PendingNavigation {
    fn enqueue_target(&mut self, target: NavigationTarget) -> Option<Navigation> {
        self.sequence = self.sequence.checked_add(1)?;
        let navigation = Navigation {
            sequence: self.sequence,
            target,
        };
        self.pending = Some(navigation.clone());
        Some(navigation)
    }
    pub fn enqueue_agents(&mut self) -> Option<Navigation> {
        self.enqueue_target(NavigationTarget::Agents(AgentSearch {
            id: String::new(),
            view: "list".into(),
        }))
    }
    pub fn enqueue(&mut self, uri: &str) -> Option<Navigation> {
        self.enqueue_target(route_for(uri)?)
    }
    pub fn pending(&self) -> Option<Navigation> {
        self.pending.clone()
    }
    pub fn acknowledge(&mut self, sequence: u64) {
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.sequence == sequence)
        {
            self.pending = None;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn uri(value: &str) -> String {
        value.replacen("devbox://", &format!("{}://", CHANNEL.config().protocol), 1)
    }
    #[test]
    fn other_channels_cannot_activate_this_apps_navigation() {
        for channel in [
            super::super::channel::AppChannel::Prod,
            super::super::channel::AppChannel::Accept,
            super::super::channel::AppChannel::Dev,
        ] {
            let uri = format!("{}://agents/a1", channel.config().protocol);
            assert_eq!(route_for(&uri).is_some(), channel == CHANNEL);
        }
    }
    #[test]
    fn links_accept_only_one_ascii_agent_id_without_query_or_extra_segments() {
        assert_eq!(
            agent_uri("a1").as_deref(),
            Some(uri("devbox://agents/a1").as_str())
        );
        for bad in ["", "a-1", "a/b", "한글"] {
            assert!(agent_uri(bad).is_none(), "{bad}");
        }
        assert_eq!(
            route_for(&uri("devbox://agents/a1")).unwrap(),
            NavigationTarget::Agents(AgentSearch {
                id: "a1".into(),
                view: "list".into()
            })
        );
        for uri in [
            "devbox://agents/",
            "https://agents/a1",
            "devbox://other/a1",
            "devbox://agents/a1/",
            "devbox://agents/a1/b2",
            "devbox://agents/a1?q=b",
            "devbox://agents/a1#x",
            "devbox://agents/a%31",
            "devbox://agents/한글",
            "devbox://agents/a-1",
            "devbox://agents/a1\n",
        ] {
            assert!(route_for(&self::uri(uri)).is_none(), "{uri}");
        }
    }
    #[test]
    fn cold_start_is_retained_until_ack_and_stale_ack_cannot_clear_second_instance() {
        let mut queue = PendingNavigation::default();
        let cold = queue.enqueue(&uri("devbox://agents/a1")).unwrap();
        assert_eq!(queue.pending(), Some(cold.clone()));
        assert!(queue.enqueue(&uri("devbox://agents/")).is_none());
        assert_eq!(queue.pending(), Some(cold.clone()));
        let second = queue.enqueue(&uri("devbox://agents/b2")).unwrap();
        assert!(second.sequence > cold.sequence);
        queue.acknowledge(cold.sequence);
        assert_eq!(queue.pending(), Some(second.clone()));
        queue.acknowledge(second.sequence);
        assert_eq!(queue.pending(), None);
        assert!(queue.enqueue(&uri("devbox://agents/b2")).unwrap().sequence > second.sequence);
    }
    #[test]
    fn tray_agents_navigation_is_retained_and_replaces_a_previous_deep_link() {
        let mut queue = PendingNavigation::default();
        let link = queue.enqueue(&uri("devbox://agents/a1")).unwrap();
        let summary = queue.enqueue_agents().unwrap();
        assert_eq!(
            summary.target,
            NavigationTarget::Agents(AgentSearch {
                id: String::new(),
                view: "list".into()
            })
        );
        queue.acknowledge(link.sequence);
        assert_eq!(queue.pending(), Some(summary));
    }
    #[test]
    fn run_targets_roundtrip_unicode_slashes_and_delimiters_and_preserve_pending_ack() {
        let run = || Some("run/한글?=&%".to_owned());
        let project = || Some("프로젝트/a".to_owned());
        let personal = || Some("personal".to_owned());
        for (project_id, owner, run_id) in [
            (project(), None, run()),
            (project(), None, None),
            (None, personal(), run()),
            (None, personal(), None),
        ] {
            let search = RunSearch {
                project_id,
                owner,
                run_id,
                task: Some("test/검사 ?&=#%".into()),
            };
            let uri = run_uri(&search).unwrap();
            assert!(uri.is_ascii());
            assert_eq!(
                route_for(&uri),
                Some(NavigationTarget::Runs(search.clone()))
            );
            let mut queue = PendingNavigation::default();
            let agent = queue.enqueue(&self::uri("devbox://agents/a1")).unwrap();
            let run = queue.enqueue(&uri).unwrap();
            queue.acknowledge(agent.sequence);
            assert_eq!(queue.pending(), Some(run.clone()));
            let json = serde_json::to_value(&run).unwrap();
            assert_eq!(json["to"], "/runs");
            for (key, value) in [("projectId", &search.project_id), ("owner", &search.owner)] {
                let sent = json["search"].get(key).and_then(|sent| sent.as_str());
                assert_eq!(sent, value.as_deref());
            }
            assert_eq!(json["search"]["task"], search.task.unwrap());
            assert_eq!(
                json["search"].get("runId").is_some(),
                search.run_id.is_some()
            );
            queue.acknowledge(run.sequence);
            assert!(queue.pending().is_none());
        }
    }
    /// `native.test.ts` of the app reads the same table.
    #[test]
    fn run_links_follow_the_table_shared_with_the_app() {
        #[derive(Deserialize)]
        struct Row {
            uri: String,
            search: serde_json::Value,
        }
        let table = include_str!("../../../src/features/notifications/run-links.json");
        let rows: Vec<Row> = serde_json::from_str(table).unwrap();
        assert!(rows.len() > 20);
        for Row { uri, search } in rows {
            let uri = self::uri(&uri);
            let target = route_for(&uri);
            if search.is_null() {
                assert_eq!(target, None, "{uri}");
                continue;
            }
            let found = serde_json::to_value(&target).unwrap();
            let expected = serde_json::json!({ "to": "/runs", "search": search });
            assert_eq!(found, expected, "{uri}");
            // The app names a run the same way, and the toast gets the same address again.
            let Ok(NavigationTarget::Runs(sent)) = serde_json::from_value(expected) else {
                panic!("the app's target is refused: {uri}");
            };
            assert_eq!(run_uri(&sent), Some(uri));
        }
    }
    #[test]
    fn run_links_reject_missing_empty_duplicated_unknown_or_malformed_fields() {
        for query in [
            "",
            "projectId=p",
            "runId=r",
            "projectId=&runId=r",
            "projectId=p&task=",
            "projectId=p&task=t&projectId=q",
            "projectId=p&task=t&x=y",
            "projectId=p&runId=%GG",
            "projectId=p&runId=%FF",
            "projectId=p&runId=%",
            "projectId=p&task=a/b",
            "projectId=p&task=a#b",
        ] {
            assert!(
                route_for(&uri(&format!("devbox://runs?{query}"))).is_none(),
                "{query}"
            );
        }
    }
}
