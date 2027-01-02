//! A fresh process, no editor attachment and no command, save, installation or edit requests.
use super::{
    Language, MAX_CHANGES, Result, SemanticInput, SemanticLocation, SemanticQuery, SemanticReason,
    SemanticReport, symbols, uri, valid_path,
};
use crate::process::{Event, Process};
use SemanticReason::{
    InvalidResponse, Limited, OutsideProject, TimedOut, Unavailable, Unsupported,
};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

const MAX_EVENTS: usize = 192;
const MAX_LINKS: usize = 32;
const MAX_LOOKUPS: usize = 6;

pub(super) fn options(language: Language) -> Value {
    match language {
        Language::Rust => json!({
            "cargo":{"autoreload":false,"buildScripts":{"enable":false},"noDeps":true,
                "metadataExtraArgs":["--offline","--locked"]},
            "procMacro":{"enable":false},"checkOnSave":false,"diagnostics":{"enable":false},
            "cachePriming":{"enable":false},"numThreads":1,
        }),
        Language::TypeScript => json!({
            "disableAutomaticTypingAcquisition":true,"plugins":[],
            "preferences":{"includePackageJsonAutoImports":"off"},
            "typescript":{"disableAutomaticTypeAcquisition":true}
        }),
        Language::Python => {
            json!({"python":{"analysis":{"indexing":false,"diagnosticMode":"openFilesOnly"}}})
        }
        Language::Go => {
            json!({"staticcheck":false,"vulncheck":"Off","buildFlags":["-mod=readonly"]})
        }
        Language::Bash => json!({"bashIde":{"shellcheckPath":"","shfmt":{"path":""}}}),
        Language::Yaml => json!({"yaml":{"schemaStore":{"enable":false},"validate":false}}),
        Language::Json => {
            json!({"provideFormatter":false,"json":{"schemaDownload":{"enable":false}}})
        }
        Language::Toml => json!({"schema":{"enabled":false}}),
    }
}

struct Client<'a> {
    process: &'a mut Process,
    options: Value,
    folder: Value,
    next: u64,
    events: usize,
    bytes: usize,
}

fn capability(value: &Value) -> bool {
    value.as_bool() == Some(true) || value.is_object()
}

impl Client<'_> {
    fn send(&self, message: Value) -> Result<()> {
        self.process.send(&message.to_string()).map_err(|_| Limited)
    }
    fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.send(json!({"jsonrpc":"2.0","method":method,"params":params}))
    }
    fn answer(&self, method: &str, message: &Value) -> Result<()> {
        let id = &message["id"];
        if !id.is_number() && !id.is_string() {
            return Err(InvalidResponse);
        }
        let result = match method {
            "workspace/configuration" => {
                let items = message["params"]["items"]
                    .as_array()
                    .ok_or(InvalidResponse)?;
                if items.len() > 32 {
                    return Err(Limited);
                }
                let values = items
                    .iter()
                    .map(|item| {
                        let section = item["section"].as_str().unwrap_or("");
                        if matches!(section, "" | "rust-analyzer" | "gopls") {
                            return &self.options;
                        }
                        let section = section.strip_prefix("rust-analyzer.").unwrap_or(section);
                        section.split('.').fold(&self.options, |v, k| &v[k])
                    })
                    .collect::<Vec<_>>();
                json!(values)
            }
            "workspace/workspaceFolders" => json!([self.folder]),
            "window/workDoneProgress/create" => Value::Null,
            "workspace/applyEdit" => json!({"applied":false}),
            _ => return self.send(
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Unsupported"}}),
            ),
        };
        self.send(json!({"jsonrpc":"2.0","id":id,"result":result}))
    }
    async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next += 1;
        let id = self.next;
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
        loop {
            let Event::Message(raw) = self.process.event().await else {
                return Err(Unavailable);
            };
            self.events += 1;
            self.bytes += raw.len();
            if self.events > MAX_EVENTS || self.bytes > 4 * 1024 * 1024 {
                return Err(Limited);
            }
            let mut message: Value = serde_json::from_str(&raw).map_err(|_| InvalidResponse)?;
            if message["jsonrpc"] != "2.0" {
                return Err(InvalidResponse);
            }
            if let Some(method) = message["method"].as_str() {
                if message.get("id").is_some() {
                    self.answer(method, &message)?;
                }
                continue;
            }
            if message["id"].as_u64() != Some(id) {
                return Err(InvalidResponse);
            }
            if message.get("error").is_some() {
                return Err(Unsupported);
            }
            return message
                .get_mut("result")
                .map(Value::take)
                .ok_or(InvalidResponse);
        }
    }
    async fn initialize(&mut self, root: &str) -> Result<(bool, bool)> {
        let params = json!({
            "processId":null,"rootUri":root,"workspaceFolders":[self.folder],
            "capabilities":{"general":{"positionEncodings":["utf-16"]},
                "workspace":{"configuration":true,"applyEdit":false},
                "textDocument":{"documentSymbol":{"hierarchicalDocumentSymbolSupport":true},
                    "definition":{"linkSupport":true},"references":{}}},
            "initializationOptions":self.options,
        });
        let output = self.request("initialize", params).await?;
        let caps = &output["capabilities"];
        let sync = &caps["textDocumentSync"];
        if !capability(&caps["documentSymbolProvider"])
            || !(matches!(sync.as_u64(), Some(1 | 2)) || sync["openClose"] == true)
            || caps["positionEncoding"]
                .as_str()
                .is_some_and(|encoding| encoding != "utf-16")
        {
            return Err(Unsupported);
        }
        self.notify("initialized", json!({}))?;
        Ok((
            capability(&caps["definitionProvider"]),
            capability(&caps["referencesProvider"]),
        ))
    }
    async fn document(
        &mut self,
        url: &str,
        syntax: &str,
        version: u32,
        text: Option<&str>,
    ) -> Result<Vec<symbols::Symbol>> {
        let Some(text) = text else { return Ok(vec![]) };
        self.notify(
            "textDocument/didOpen",
            json!({"textDocument":{"uri":url,"languageId":syntax,"version":version,"text":text}}),
        )?;
        let raw = self
            .request(
                "textDocument/documentSymbol",
                json!({"textDocument":{"uri":url}}),
            )
            .await?;
        symbols::parse(text, url, &raw)
    }
    async fn links(&mut self, root: &Path, url: &str, report: &mut SemanticReport) -> Result<()> {
        let mut queried = 0;
        let mut remaining = MAX_LINKS;
        for row in &mut report.symbols {
            let Some(line) = row.line else { continue };
            let Some(character) = row.column else {
                report.limited = true;
                continue;
            };
            if queried >= MAX_LOOKUPS || remaining == 0 {
                report.limited = true;
                break;
            }
            queried += 1;
            let mut point = json!({"textDocument":{"uri":url},"position":{"line":line-1,"character":character}});
            if report.definition {
                let response = self
                    .request("textDocument/definition", point.clone())
                    .await?;
                row.definitions = locations(root, &response, &mut remaining, &mut report.limited)?;
            }
            if report.references {
                if remaining == 0 {
                    report.limited = true;
                    break;
                }
                point["context"] = json!({"includeDeclaration":false});
                let response = self.request("textDocument/references", point).await?;
                row.references = locations(root, &response, &mut remaining, &mut report.limited)?;
            }
        }
        Ok(())
    }
}

fn coordinates(point: &Value) -> Option<(u32, u32)> {
    Some((
        point["line"].as_u64()?.try_into().ok()?,
        point["character"].as_u64()?.try_into().ok()?,
    ))
}

fn location(root: &Path, row: &Value) -> Option<SemanticLocation> {
    let (url, range) = if let Some(url) = row["uri"].as_str() {
        (url, &row["range"])
    } else {
        (row["targetUri"].as_str()?, &row["targetSelectionRange"])
    };
    // Lexical filtering only. The daemon resolves this through the held folder,
    // then confirms the selection against the actual file before replying.
    let decoded = uri::file_path(url)?;
    let path = decoded.strip_prefix(root).ok()?.to_str()?;
    if !valid_path(path) {
        return None;
    }
    let start = coordinates(&range["start"])?;
    let end = coordinates(&range["end"])?;
    if start.0 != end.0 || start >= end {
        return None;
    }
    if row.get("targetUri").is_some()
        && (coordinates(&row["targetRange"]["start"])? > start
            || coordinates(&row["targetRange"]["end"])? < end)
    {
        return None;
    }
    Some(SemanticLocation {
        path: path.to_owned(),
        line: start.0.checked_add(1)?,
        digest: String::new(),
        columns: Some((start.1, end.1)),
    })
}

pub(super) fn locations(
    root: &Path,
    raw: &Value,
    remaining: &mut usize,
    limited: &mut bool,
) -> Result<Vec<SemanticLocation>> {
    let items = match raw {
        Value::Null => return Ok(vec![]),
        Value::Array(items) => items.as_slice(),
        Value::Object(_) => std::slice::from_ref(raw),
        _ => return Err(InvalidResponse),
    };
    let mut entries = vec![];
    for item in items {
        if *remaining == 0 || entries.len() == 8 {
            *limited = true;
            break;
        }
        let Some(place) = location(root, item) else {
            *limited = true;
            continue;
        };
        if !entries.contains(&place) {
            entries.push(place);
            *remaining -= 1;
        }
    }
    Ok(entries)
}

pub(super) async fn compare(
    process: &mut Process,
    query: &SemanticQuery,
    input: &SemanticInput,
    language: Language,
    syntax: &str,
) -> Result<SemanticReport> {
    let root = uri::file_uri(&input.root).ok_or(OutsideProject)?;
    let path = input.root.join(&input.path);
    let current_uri = uri::file_uri(&path).ok_or(OutsideProject)?;
    let original = input.from_path.as_ref().unwrap_or(&input.path);
    let before_uri = uri::file_uri(&input.root.join(original)).ok_or(OutsideProject)?;
    let mut options = options(language);
    if language == Language::Rust {
        // A standalone root suppresses workspace discovery and cargo metadata/builds.
        options["linkedProjects"] = json!([path]);
    }
    let mut client = Client {
        process,
        options,
        folder: json!({"uri":root,"name":"worktree"}),
        next: 0,
        events: 0,
        bytes: 0,
    };
    let (definition, references) =
        tokio::time::timeout(Duration::from_secs(4), client.initialize(&root))
            .await
            .map_err(|_| TimedOut)??;
    let before = client
        .document(&before_uri, syntax, 1, input.before.as_deref())
        .await?;
    if input.before.is_some() {
        client.notify(
            "textDocument/didClose",
            json!({"textDocument":{"uri":before_uri}}),
        )?;
    }
    let current = client
        .document(&current_uri, syntax, 2, input.current.as_deref())
        .await?;
    let mut changes = symbols::changes(&before, &current, original != &input.path);
    let limited = changes.len() > MAX_CHANGES || before.iter().chain(&current).any(|s| s.flat);
    changes.truncate(MAX_CHANGES);
    let mut report = SemanticReport {
        id: query.id.clone(),
        path: query.path.clone(),
        project_id: Some(input.project_id.clone()),
        work_path: Some(input.path.clone()),
        work_digest: None,
        base: Some(input.base.clone()),
        base_path: Some(input.base_path.clone()),
        reason: None,
        symbols: changes,
        definition,
        references,
        limited,
    };
    if !matches!(
        tokio::time::timeout(
            Duration::from_secs(2),
            client.links(&input.root, &current_uri, &mut report)
        )
        .await,
        Ok(Ok(()))
    ) {
        report.limited = true;
    }
    Ok(report)
}
