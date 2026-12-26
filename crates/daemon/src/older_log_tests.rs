//! Wire decoder from v1.0.5 crates/observe/src/model.rs, including strict run sources.
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum LogSource {
    Run { run_id: String },
    File { path: String },
    Container { id: String },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogStream {
    Stdout,
    Stderr,
    System,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogLine {
    pub src: LogSource,
    pub ts: String,
    pub stream: LogStream,
    pub text: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceCursor {
    pub source: LogSource,
    pub identity: String,
    pub stream: LogStream,
    pub offset: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchCursor {
    pub sources: Vec<SourceCursor>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub items: Vec<LogLine>,
    pub next_cursor: Option<SearchCursor>,
}

#[test]
fn look_version_one_reads_a_mixed_log_page_and_its_cursor() {
    use serde_json::json;
    let old = json!({"kind":"run","runId":"run-1"});
    let new = json!({"kind":"run","runId":"run-1","attemptId":"first"});
    let page = json!({
        "items":[
          {"src":old,"ts":"t","stream":"system","text":"marker"},
          {"src":new,"ts":"t","stream":"stdout","text":"current"},
          {"src":{"kind":"file","path":"/fixture"},"ts":"t","stream":"stderr","text":"another"}
        ],
        "nextCursor":{"sources":[{"source":new,"identity":"i","stream":"stdout","offset":12}]}
    });
    let answer = serde_json::value::to_raw_value(&page).expect("page");
    assert!(serde_json::from_str::<SearchResult>(answer.get()).is_err());
    let current: devbox_observe::SearchResult =
        serde_json::from_str(answer.get()).expect("current");
    assert!(
        matches!(&current.items[1].src,devbox_observe::LogSource::Run{attempt_id:Some(id),..} if id=="first")
    );
    let older = super::readable("logs.search", answer);
    let result: SearchResult = serde_json::from_str(older.get()).expect("1.0.5");
    assert_eq!(result.items.len(), 3);
    assert_eq!(result.items[1].src, result.items[0].src);
    assert_eq!(result.next_cursor.expect("cursor").sources[0].offset, 12);
}
