//! Every line the adapter writes, checked against the recorded schema.

use super::fixture;
use crate::adapter::Step;
use serde_json::{Map, Value};

/// The lines the adapter wrote, each checked against the schema.
pub(in crate::adapter::codex) fn written(step: &Step) -> Vec<Value> {
    step.writes
        .iter()
        .map(|write| {
            let line = write.bytes.strip_suffix(b"\n").expect("a line feed");
            assert!(!line.contains(&b'\n'), "one line");
            let line: Value = serde_json::from_slice(line).expect("JSON");
            assert!(line.get("jsonrpc").is_none());
            check_schema(&line);
            line
        })
        .collect()
}

fn check_schema(line: &Value) {
    let Some(method) = line["method"].as_str() else {
        check_reply(line);
        return;
    };
    let definition = match method {
        "initialized" => {
            assert!(line.get("params").is_none());
            return;
        }
        "initialize" => "InitializeParams",
        "account/read" => "GetAccountParams",
        "model/list" => "ModelListParams",
        "config/read" => "ConfigReadParams",
        "skills/list" => "SkillsListParams",
        "thread/start" => "ThreadStartParams",
        "thread/resume" => "ThreadResumeParams",
        "turn/start" => "TurnStartParams",
        "turn/steer" => "TurnSteerParams",
        "turn/interrupt" => "TurnInterruptParams",
        "thread/compact/start" => "ThreadCompactStartParams",
        "thread/read" => "ThreadReadParams",
        "thread/turns/list" => "ThreadTurnsListParams",
        "thread/items/list" => "ThreadItemsListParams",
        "thread/backgroundTerminals/list" => "ThreadBackgroundTerminalsListParams",
        "thread/backgroundTerminals/terminate" => "ThreadBackgroundTerminalsTerminateParams",
        _ => panic!("no definition named for {method}"),
    };
    let definitions = definitions();
    let mut params = line["params"].as_object().expect("params").clone();
    // What is inside `config` is Codex's own settings.
    if params.contains_key("config") {
        let known = &definitions[definition]["properties"]["config"];
        assert!(!known.is_null(), "{method} has no config");
        params.remove("config");
    }
    let params = Value::Object(params);
    assert!(
        fits(
            &definitions,
            named(&definitions, definition),
            &params,
            &Map::new()
        ),
        "{method} writes a field the schema lacks: {params}"
    );
}

/// A reply to a request of the server. An error has no definition.
fn check_reply(line: &Value) {
    let result = &line["result"];
    if result.is_null() {
        return;
    }
    let shapes: [(&str, &[&str]); 4] = [
        (
            "decision",
            &[
                "CommandExecutionRequestApprovalResponse",
                "FileChangeRequestApprovalResponse",
            ],
        ),
        ("permissions", &["PermissionsRequestApprovalResponse"]),
        ("action", &["McpServerElicitationRequestResponse"]),
        ("answers", &["ToolRequestUserInputResponse"]),
    ];
    let (_, names) = shapes
        .iter()
        .find(|(field, _)| !result[*field].is_null())
        .unwrap_or_else(|| panic!("no definition named for {result}"));
    let definitions = definitions();
    for name in *names {
        let node = named(&definitions, name);
        assert!(
            fits(&definitions, node, result, &Map::new()),
            "{name} lacks a field of {result}"
        );
    }
}

fn definitions() -> Value {
    let mut schema: Value = serde_json::from_str(&fixture("schema.json")).expect("the schema");
    schema["definitions"].take()
}

fn named<'a>(all: &'a Value, name: &str) -> &'a Value {
    assert!(!all[name].is_null(), "no definition {name}");
    &all[name]
}

/// Whether every field of `value` is one `node` defines.
fn fits(all: &Value, node: &Value, value: &Value, inherited: &Map<String, Value>) -> bool {
    if let Some(name) = node["$ref"].as_str() {
        let name = name.rsplit('/').next().expect("a name");
        return fits(all, named(all, name), value, inherited);
    }
    let mut known = inherited.clone();
    if let Some(properties) = node["properties"].as_object() {
        known.extend(properties.clone());
    }
    for group in ["anyOf", "oneOf", "allOf"] {
        if let Some(branches) = node[group].as_array() {
            return branches
                .iter()
                .any(|branch| fits(all, branch, value, &known));
        }
    }
    let typed = |name: &str| match &node["type"] {
        Value::String(one) => one == name,
        Value::Array(many) => many.iter().any(|one| one == name),
        _ => true,
    };
    if let Some(options) = node["enum"].as_array() {
        return options.contains(value);
    }
    match value {
        Value::Object(fields) => {
            typed("object")
                && (known.is_empty()
                    || fields.iter().all(|(name, value)| {
                        known
                            .get(name)
                            .is_some_and(|node| fits(all, node, value, &Map::new()))
                    }))
        }
        Value::Array(items) => {
            typed("array")
                && items
                    .iter()
                    .all(|item| fits(all, &node["items"], item, &Map::new()))
        }
        Value::String(_) => typed("string"),
        Value::Bool(_) => typed("boolean"),
        Value::Number(_) => typed("integer") || typed("number"),
        Value::Null => typed("null"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    #[should_panic(expected = "no definition")]
    fn a_reference_the_schema_lacks_fails_the_check() {
        let definitions = json!({});
        let node = json!({"$ref": "#/definitions/Missing"});
        fits(&definitions, &node, &json!({}), &Map::new());
    }
}
