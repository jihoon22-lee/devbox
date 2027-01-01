//! `devbox mcp` and the CLI of sessions started before an update keep running their older binary.
//! It reads a whole list at once, so one item of a shape it does not know fails all of it.
use devbox_protocol::{CommonError, DispatchError};
use serde_json::{Value, value::RawValue};

/// Older windows disconnect the whole channel on unrecognized errors.
/// Filter a copy of the reply, leaving the shared receipt intact.
pub(crate) fn compatible(
    method: &str,
    result: Result<Box<RawValue>, DispatchError>,
    older: bool,
    receipt_errors: bool,
) -> Result<Box<RawValue>, DispatchError> {
    match result {
        Ok(answer) if older => Ok(readable(method, answer)),
        Err(e)
            if !receipt_errors
                && matches!(e.error.code.as_str(), "request_capacity" | "result_unknown") =>
        {
            Err(DispatchError::common(CommonError::Internal))
        }
        other => other,
    }
}

// Queries run directly in the connection task. Limit the compatibility
// selection to that request, including when other clients share this daemon.
pub(crate) struct Viewer {
    pub older: bool,
    pub app: bool,
}
tokio::task_local!(pub(crate) static VIEWER: Viewer);

/// Differs from the daemon's version and precedes 1.1. An unreadable version counts as older.
pub(crate) fn is_older(version: &str, daemon: &str) -> bool {
    if version == daemon {
        return false;
    }
    // Only major and minor count, so that a 1.1 prerelease reads the new shape.
    let mut parts = version.split('.').map(str::parse::<u64>);
    match (parts.next(), parts.next()) {
        (Some(Ok(major)), Some(Ok(minor))) => (major, minor) < (1, 1),
        _ => true,
    }
}

/// Keep page metadata and cursors while adapting items the v1.0.5 client cannot decode.
pub(crate) fn readable(method: &str, answer: Box<RawValue>) -> Box<RawValue> {
    if method == "logs.search" {
        let Ok(mut page) = serde_json::from_str::<devbox_observe::SearchResult>(answer.get())
        else {
            return answer;
        };
        for line in &mut page.items {
            crate::logs::whole_run(&mut line.src);
        }
        if let Some(cursor) = &mut page.next_cursor {
            for entry in &mut cursor.sources {
                crate::logs::whole_run(&mut entry.source);
            }
        }
        return serde_json::value::to_raw_value(&page).unwrap_or(answer);
    }
    let adapt: fn(&mut Value) -> bool = match method {
        "search.notes" => |hit| {
            if let Some(fields) = hit.as_object_mut() {
                fields.remove("found");
                fields.remove("titleRangesUtf16");
            }
            true
        },
        "agents.list" => |task| reads_as_1_0_5(task),
        // A personal run has no project, which 1.0.5 requires.
        "runtime.runs" => |run| run["projectId"].is_string(),
        _ => return answer,
    };
    let Ok(mut list) = serde_json::from_str::<Value>(answer.get()) else {
        return answer;
    };
    if let Some(items) = list.get_mut("items").and_then(Value::as_array_mut) {
        items.retain_mut(adapt);
    }
    serde_json::value::to_raw_value(&list).unwrap_or(answer)
}

/// The closed reasons are written out: the old program does not learn the ones added later.
fn reads_as_1_0_5(task: &Value) -> bool {
    task["projectId"].is_string()
        && task["baseBranch"].is_string()
        && match &task["closedHow"] {
            Value::Null => true,
            how => matches!(
                how.as_str(),
                Some("merged" | "pullRequest" | "discarded" | "archived")
            ),
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_clients_before_one_one_are_older() {
        for older in ["1.0.5", "1.0.0-rc.1", "0.9.0", "", "unknown", "1"] {
            assert!(is_older(older, "1.1.1"), "{older}");
        }
        for current in ["1.1.0", "1.1.0-rc.1", "1.1.1", "2.0.0"] {
            assert!(!is_older(current, "1.1.1"), "{current}");
        }
        for same in ["1.0.5", "unknown"] {
            assert!(!is_older(same, same), "{same}");
        }
    }

    fn answer(value: &Value) -> Box<RawValue> {
        RawValue::from_string(value.to_string()).expect("fixture JSON")
    }

    #[test]
    fn ended_tasks_are_left_out_and_the_cursor_stays() {
        let task = |id: &str, how: Option<&str>| json!({"id":id,"projectId":"p","baseBranch":"main","closedHow":how});
        let old = [
            task("open", None),
            task("merged", Some("merged")),
            task("pr", Some("pullRequest")),
            task("discarded", Some("discarded")),
            task("archived", Some("archived")),
        ];
        let mut items = old.to_vec();
        items.insert(1, task("ended", Some("ended")));
        items.insert(3, task("imported", Some("imported")));
        items.push(json!({"id":"unlinked","projectId":null,"baseBranch":"main","closedHow":null}));
        items.push(json!({"id":"baseless","projectId":"p","baseBranch":null,"closedHow":null}));
        let listed = answer(&json!({"rev":"7","items":items,"nextAfterId":"ended"}));
        let kept: Value =
            serde_json::from_str(readable("agents.list", listed).get()).expect("answer");
        assert_eq!(kept, json!({"rev":"7","items":old,"nextAfterId":"ended"}));
    }

    #[test]
    fn an_older_client_still_lists_project_runs() {
        let project = json!({"id":"a","projectId":"p","defId":"web"});
        let listed = answer(&json!({"rev":"7",
            "items":[{"id":"b","projectId":null,"defId":"web"},project],
            "nextCursor":{"startedMs":1,"id":"b"}}));
        let kept: Value =
            serde_json::from_str(readable("runtime.runs", listed).get()).expect("answer");
        assert_eq!(
            kept,
            json!({"rev":"7","items":[project],"nextCursor":{"startedMs":1,"id":"b"}})
        );
    }

    #[test]
    fn old_note_search_reads_a_mixed_page_without_losing_hits() {
        #[derive(serde::Deserialize, serde::Serialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct NoteHit {
            path: String,
            title: String,
            snippet: String,
            ranges_utf16: Vec<(u32, u32)>,
        }
        #[derive(serde::Deserialize, serde::Serialize)]
        #[serde(deny_unknown_fields)]
        struct NoteHits {
            rev: String,
            items: Vec<NoteHit>,
            truncated: bool,
        }
        let mut page = json!({"rev":"9","truncated":true,"items":[
            {"path":"a.md","title":"a","snippet":"word","rangesUtf16":[[0,4]],"found":{"atUtf16":7,"text":"word"}},
            {"path":"b.md","title":"word","snippet":"b","rangesUtf16":[],"titleRangesUtf16":[[0,4]]}
        ]});
        let raw = answer(&page);
        assert!(serde_json::from_str::<NoteHits>(raw.get()).is_err());
        let current: devbox_search::NoteHits = serde_json::from_str(raw.get()).expect("current");
        assert_eq!(serde_json::to_value(current).expect("page"), page);
        let older = readable("search.notes", raw);
        let result: NoteHits = serde_json::from_str(older.get()).expect("1.0.5");
        page["items"][0]
            .as_object_mut()
            .expect("body")
            .remove("found");
        page["items"][1]
            .as_object_mut()
            .expect("title")
            .remove("titleRangesUtf16");
        assert_eq!(serde_json::to_value(result).expect("older page"), page);
    }

    #[test]
    fn answers_of_other_methods_stay_as_they_are() {
        let other = answer(&json!({"items":[{"id":"x","projectId":null}]}));
        let text = other.get().to_owned();
        assert_eq!(readable("agents.get", other).get(), text);
    }
}

#[cfg(test)]
#[path = "older_log_tests.rs"]
mod older_logs;
