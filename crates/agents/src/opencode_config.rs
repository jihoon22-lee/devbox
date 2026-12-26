//! OpenCode's inline settings as passed to the terminal.
use serde_json::value::{RawValue, to_raw_value};
use std::collections::BTreeMap;

/// Append the plugin to an inline JSON object without interpreting other settings.
pub fn with_plugin(content: &str, plugin: &str) -> Option<String> {
    let mut config: BTreeMap<String, Box<RawValue>> = serde_json::from_str(content).ok()?;
    let mut plugins: Vec<Box<RawValue>> = match config.remove("plugin") {
        Some(raw) => serde_json::from_str(raw.get()).ok()?,
        None => Vec::new(),
    };
    if !plugins
        .iter()
        .any(|raw| serde_json::from_str::<String>(raw.get()).is_ok_and(|url| url == plugin))
    {
        plugins.push(to_raw_value(plugin).ok()?);
    }
    config.insert("plugin".into(), to_raw_value(&plugins).ok()?);
    // Raw values may include formatting outside strings. Literal line breaks inside strings are invalid JSON.
    Some(
        serde_json::to_string(&config)
            .ok()?
            .replace(['\r', '\n'], ""),
    )
}

#[cfg(test)]
mod tests {
    use super::with_plugin;
    use serde_json::{Value, json};

    #[test]
    fn adds_the_plugin_last_once_and_keeps_other_keys() {
        let url = "file:///plugin";
        for input in [r#"{"model":"m"}"#, r#"{"model":"m","plugin":[]}"#] {
            let output = with_plugin(input, url).expect("config");
            assert_eq!(
                serde_json::from_str::<Value>(&output).expect("json"),
                json!({"model":"m","plugin":[url]})
            );
        }
        let input = "{\n\"plugin\":[\"a\"],\"nested\":{\n\"key\":true}}";
        let output = with_plugin(input, url).expect("config");
        assert_eq!(output.lines().count(), 1);
        assert_eq!(
            serde_json::from_str::<Value>(&output).expect("json"),
            json!({"nested":{"key":true},"plugin":["a",url]})
        );
        assert_eq!(with_plugin(&output, url), Some(output));
    }

    #[test]
    fn rejects_non_objects_non_arrays_and_comments() {
        for raw in [
            "[]",
            "null",
            r#"{"plugin":null}"#,
            r#"{"plugin":"url"}"#,
            "{/* comment */}",
        ] {
            assert!(with_plugin(raw, "file:///plugin").is_none());
        }
    }
}
