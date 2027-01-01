use super::*;
use serde_json::{Value, json};

const URI: &str = "file:///owned/src/lib.rs";

fn symbol(name: &str, line: u32, body: &str) -> Value {
    let from = body.find(name).expect("name");
    let start = body[..from].encode_utf16().count();
    let position = |n| json!({"line":line,"character":n});
    json!({
        "name":name, "kind":12,
        "range":{"start":position(0),"end":position(body.encode_utf16().count())},
        "selectionRange":{"start":position(start),"end":position(start+name.encode_utf16().count())},
    })
}

#[test]
fn a_unique_body_allows_a_rename_but_edits_and_duplicate_bodies_do_not() {
    let before = "fn one() { 10 }\nfn two() { 20 }\nfn old() { 40 }";
    let after = "fn first() { 10 }\nfn two() { 30 }\nfn new() { 50 }";
    let parse = |text: &str, names: &[&str]| {
        let raw = names
            .iter()
            .zip(text.lines())
            .enumerate()
            .map(|(i, (n, s))| symbol(n, i as u32, s))
            .collect();
        symbols::parse(text, URI, &Value::Array(raw)).expect("positions")
    };
    let old = parse(before, &["one", "two", "old"]);
    let new = parse(after, &["first", "two", "new"]);
    let compared = symbols::changes(&old, &new, false);
    assert!(
        compared
            .iter()
            .any(|row| row.change == SemanticChangeKind::Renamed
                && row.before_name.as_deref() == Some("one")
                && row.name == "first")
    );
    assert!(
        compared
            .iter()
            .any(|row| row.change == SemanticChangeKind::Changed && row.name == "two")
    );
    assert!(
        compared
            .iter()
            .any(|row| row.change == SemanticChangeKind::Removed && row.name == "old")
    );
    assert!(
        compared
            .iter()
            .any(|row| row.change == SemanticChangeKind::Added && row.name == "new")
    );
    let old = parse("fn a() { 1 }\nfn b() { 1 }", &["a", "b"]);
    let new = parse("fn c() { 1 }\nfn d() { 1 }", &["c", "d"]);
    assert!(
        symbols::changes(&old, &new, false)
            .iter()
            .all(|row| row.change != SemanticChangeKind::Renamed)
    );
}

#[test]
fn utf16_columns_are_validated_and_flat_foreign_locations_are_rejected() {
    let body = "/*😀*/ fn α() {}";
    let mut raw = symbol("α", 0, body);
    let parsed = symbols::parse(body, URI, &json!([raw])).expect("utf16");
    assert_eq!(parsed.len(), 1);
    raw["selectionRange"]["start"]["character"] = json!(3);
    assert!(symbols::parse(body, URI, &json!([raw])).is_err());
    let flat = json!([{"name":"foreign","kind":12,"location":{"uri":"file:///other/src/lib.rs","range":raw["range"]}}]);
    assert!(symbols::parse(body, URI, &flat).is_err());
}

#[test]
fn a_line_shift_is_not_a_move_but_the_same_definition_in_a_renamed_file_is() {
    let body = "fn retained() { true }";
    let old = symbols::parse(body, URI, &json!([symbol("retained", 0, body)])).expect("before");
    let new = symbols::parse(
        &format!("\n{body}"),
        URI,
        &json!([symbol("retained", 1, body)]),
    )
    .expect("after");
    assert!(symbols::changes(&old, &new, false).is_empty());
    assert_eq!(
        symbols::changes(&old, &new, true)[0].change,
        SemanticChangeKind::Moved
    );
}

#[test]
fn rust_comparison_does_not_request_build_scripts_proc_macros_or_check_on_save() {
    let options = client::options(crate::Language::Rust);
    assert_eq!(options["cargo"]["buildScripts"]["enable"], false);
    assert_eq!(options["procMacro"]["enable"], false);
    assert_eq!(options["checkOnSave"], false);
}

#[test]
fn locations_must_be_relative_to_this_worktree_and_bounded() {
    let mut left = 2;
    let mut limited = false;
    let range = json!({"start":{"line":2,"character":1},"end":{"line":2,"character":3}});
    let response = json!([
        {"uri":"file:///owned/../elsewhere","range":range},
        {"uri":"file:///owned-other/path","range":range},
        {"uri":"file:///owned/.git/config","range":range},
        {"uri":"file:///owned/src/lib.rs","range":range},
        {"targetUri":"file:///owned/tests/api.rs","targetRange":range,"targetSelectionRange":range},
        {"uri":"file:///owned/extra","range":range},
    ]);
    let locations = client::locations(Path::new("/owned"), &response, &mut left, &mut limited)
        .expect("bounded");
    assert!(limited);
    assert_eq!(locations.len(), 2);
    assert_eq!(locations[0].path, "src/lib.rs");
    assert_eq!(locations[0].line, 3);
    assert_eq!(locations[1].path, "tests/api.rs");
}

#[test]
fn incomplete_reversed_or_stale_location_ranges_cannot_become_navigation() {
    let position = |column| json!({"line":0,"character":column});
    let selection = json!({"start":position(2),"end":position(5)});
    let response = json!([
        {"uri":URI,"range":{"start":{"line":0}}},
        {"uri":URI,"range":{"start":position(8),"end":position(1)}},
        {"targetUri":URI,"targetSelectionRange":selection,
         "targetRange":{"start":position(3),"end":position(5)}},
        {"uri":URI,"range":selection}
    ]);
    let mut limited = false;
    let mut budget = 8;
    let links = client::locations(Path::new("/owned"), &response, &mut budget, &mut limited)
        .expect("valid subset");
    assert!(limited);
    assert_eq!(links.len(), 1);
    assert!(links[0].confirms("😀add()", "add"));
    assert!(!links[0].confirms("b😀add()", "add"));
    assert!(!links[0].confirms("😀a", "add"));
    assert!(!links[0].confirms("😀new(add)", "add"));
}

#[test]
fn only_verified_navigation_has_a_digest_of_the_entire_folder_text() {
    let mut limited = false;
    let mut remaining = 2;
    let raw = json!({
        "uri":URI,"digest":"not-a-server-authority",
        "range":{"start":{"line":0,"character":0},"end":{"line":0,"character":3}}
    });
    let mut links = client::locations(Path::new("/owned"), &raw, &mut remaining, &mut limited)
        .expect("candidate");
    let link = &mut links[0];
    assert!(link.digest.is_empty());
    assert!(VerifiedText::new("abc".into()).bind(link, "abc"));
    let first = link.digest.clone();
    assert_eq!(
        first,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert!(VerifiedText::new("abc // changed".into()).bind(link, "abc"));
    assert_ne!(link.digest, first);
    assert!(!VerifiedText::new("xyz".into()).bind(link, "abc"));
    assert!(link.digest.is_empty());
}

fn source(root: PathBuf) -> (SemanticQuery, SemanticInput) {
    (
        SemanticQuery {
            id: "a".into(),
            path: "nested/lib.rs".into(),
            expect: "first".into(),
        },
        SemanticInput {
            root,
            project_id: "p".into(),
            path: "lib.rs".into(),
            base_path: "nested/lib.rs".into(),
            before: Some("fn add() { 1 }".into()),
            current: Some("fn add() { 2 }".into()),
            base: "same".into(),
            from_path: None,
        },
    )
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_deleted_document_cannot_overlay_an_existing_file_or_a_linked_directory() {
    let root = tempfile::tempdir().expect("owned");
    let work = root.path().join("work");
    std::fs::create_dir(&work).expect("work");
    std::os::unix::fs::symlink("..", work.join("outside")).expect("link");
    std::fs::write(work.join("new.rs"), "").expect("replacement");
    assert!(vacant(&work, "missing/old.rs").await);
    assert!(!vacant(&work, "outside/missing.rs").await);
    assert!(!vacant(&work, "new.rs").await);
    assert!(!vacant(&work, "../missing.rs").await);
}

#[tokio::test]
async fn no_install_or_process_for_a_missing_engine_or_unsafe_path() {
    let root = tempfile::tempdir().expect("root");
    let service = LspService::with_specs("".into(), crate::servers::catalog());
    let (query, input) = source(root.path().to_owned());
    assert_eq!(
        service.semantic(&query, input).await.reason,
        Some(SemanticReason::MissingServer)
    );
    let (_, mut input) = source(root.path().to_owned());
    input.path = "../other.rs".into();
    assert_eq!(
        service.semantic(&query, input).await.reason,
        Some(SemanticReason::OutsideProject)
    );
}

#[cfg(unix)]
#[tokio::test]
async fn isolated_server_sees_only_virtual_snapshots_and_cannot_edit_messages_into_the_workspace() {
    use crate::servers::ServerSpec;
    let root = tempfile::tempdir().expect("owned");
    let path = root.path().join("lib.rs");
    std::fs::write(&path, "fn add() { 2 }").expect("fixture");
    let script = r#"import json, sys, os
assert os.environ.get('CARGO_NET_OFFLINE') == 'true'
def read():
    n=int(sys.stdin.buffer.readline().split(b':')[1])
    assert sys.stdin.buffer.readline().strip() == b''
    return json.loads(sys.stdin.buffer.read(n))
def send(packet):
    raw=json.dumps(dict(jsonrpc='2.0',**packet)).encode()
    sys.stdout.buffer.write(b'Content-Length: %d\r\n\r\n'%len(raw)+raw)
    sys.stdout.buffer.flush()
turn=0
while True:
    p=read()
    method=p.get('method')
    params=p.get('params')
    if method=='initialize':
        opts=params['initializationOptions']
        assert not opts['cargo']['buildScripts']['enable']
        assert not opts['procMacro']['enable'] and not opts['checkOnSave']
        assert len(opts['linkedProjects'])==1
        root=params['rootUri']
        result={'capabilities':{'textDocumentSync':2,'documentSymbolProvider':{},'definitionProvider':True,'referencesProvider':True}}
    elif method=='textDocument/didOpen':
        turn+=1
        doc=params['textDocument']
        assert doc['text']=='fn add() { %d }'%turn
        assert doc['uri']==root+'/lib.rs'
        continue
    elif method in ('textDocument/didClose','initialized'):continue
    elif method=='textDocument/documentSymbol':
        def at(value):return {'line':0,'character':value}
        span={'start':at(3),'end':at(6)}
        result=[{'name':'add','kind':12,'range':{'start':at(0),'end':at(14)},'selectionRange':span}]
    elif method=='textDocument/definition':
        assert params['position']==at(3) and turn==2
        send({'id':'edit','method':'workspace/applyEdit','params':{}})
        assert read()['result']['applied']==False
        result={'uri':root+'/lib.rs','range':span}
    elif method=='textDocument/references':
        assert not params['context']['includeDeclaration']
        result=[{'uri':root+'/tests/add.rs','range':span}]
    else:raise AssertionError()
    send({'id':p['id'],'result':result})
"#;
    let service = LspService::with_specs(
        std::env::var_os("PATH").unwrap_or_default(),
        vec![ServerSpec {
            language: Language::Rust,
            command: "python3".into(),
            args: vec!["-c".into(), script.into()],
            install: None,
        }],
    );
    let (query, input) = source(root.path().to_owned());
    let result = service.semantic(&query, input).await;
    assert_eq!(result.reason, None);
    assert_eq!(result.symbols[0].change, SemanticChangeKind::Changed);
    assert_eq!(result.symbols[0].definitions[0].path, "lib.rs");
    assert_eq!(result.symbols[0].references[0].path, "tests/add.rs");
    assert_eq!(
        std::fs::read_to_string(path).expect("unchanged"),
        "fn add() { 2 }"
    );
}
