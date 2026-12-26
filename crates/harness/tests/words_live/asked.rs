//! The server that Devbox is to inject: every fake starts it as its tool does (who starts it, and
//! what its standard input is), and the words that use it.

use super::{ALL, Hook, Live, PATIENCE, Place, fixtures};
use crate::{common, running};
use devbox_harness::adapter::{Command, Event, Family, TurnEnd};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

const NAME: &str = "devbox_delegate_1a2b3c4d";

/// What the server, or for omp the test in its place, was given.
#[derive(Default)]
struct Seen {
    log: PathBuf,
    /// The lines omp said about its host tools.
    host: RefCell<Vec<Value>>,
}

impl Seen {
    fn log(&self) -> Vec<Value> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    fn server(&self) -> Option<Value> {
        self.log()
            .iter()
            .find(|line| !line["start"].is_null())
            .map(|line| line["start"].clone())
    }

    /// Whether a call has arrived, or one was called back.
    fn has(&self, family: Family, stopped: bool) -> bool {
        if family == Family::Omp {
            let wanted = if stopped {
                "host_tool_cancel"
            } else {
                "host_tool_call"
            };
            return self.host.borrow().iter().any(|line| line["type"] == wanted);
        }
        let wanted = if stopped {
            "notifications/cancelled"
        } else {
            "tools/call"
        };
        self.log()
            .iter()
            .any(|line| line["received"]["method"] == wanted)
    }
}

fn result_of(call: &Value) -> Value {
    let text = call["arguments"]["text"].as_str().unwrap_or("pong");
    json!({"type": "host_tool_result", "id": call["id"],
        "result": {"content": [{"type": "text", "text": text}]}})
}

/// Gives the tool the server the way it takes one.
fn open(place: &Place) -> (Live, Rc<Seen>) {
    let seen = Rc::new(Seen {
        log: place.home.path().join("ping.jsonl"),
        ..Seen::default()
    });
    let script = fixtures().join("../tests/words_live/ping.py");
    let command = "python3";
    let arguments = json!([script, seen.log]);
    let mut extra = Vec::new();
    match place.family {
        Family::Claude => {
            let config = json!({"mcpServers": {NAME: {"command": command, "args": arguments}}});
            extra.push(format!("--mcp-config={config}"));
        }
        // This test registers ping outside the adapter and has no approval responder.
        Family::Omp => extra.push("--approval-mode=yolo".into()),
        Family::Pi => {
            let file = place.home.path().join("delegate.js");
            let text = format!(
                "export default function (pi) {{ pi.registerMcpServer({}, {{command: {}, args: {arguments}, \
                 exposure: \"direct\", timeout: 120}}); }}",
                json!(NAME),
                json!(command),
            );
            std::fs::write(&file, text).expect("the extension");
            extra.extend(["-e".to_owned(), file.display().to_string()]);
        }
        _ => {}
    }
    let family = place.family;
    let sent = move |line: &mut Value| {
        let method = line["method"].as_str().unwrap_or_default().to_owned();
        match family {
            Family::Synthetic if line["open"].is_object() => {
                line["open"]["delegate"] =
                    json!({"server": NAME, "program": command, "arguments": arguments});
            }
            Family::Codex if method == "thread/start" => {
                line["params"]["config"]["mcp_servers"][NAME] = json!({"command": command,
                    "args": arguments, "default_tools_approval_mode": "approve"});
            }
            Family::OpenCode | Family::Antigravity if method == "session/new" => {
                line["params"]["mcpServers"] =
                    json!([{"name": NAME, "command": command, "args": arguments, "env": []}]);
            }
            _ => return false,
        }
        true
    };
    let host = seen.clone();
    let mut held: Vec<Value> = Vec::new();
    let heard = move |line: &Value| {
        if family != Family::Omp {
            return None;
        }
        if line["type"] == "response" && line["command"] == "set_host_tools" {
            host.host.borrow_mut().push(line.clone());
            return Some(Vec::new());
        }
        let kind = line["type"].as_str().unwrap_or_default();
        if !kind.starts_with("host_tool_") {
            return None;
        }
        if kind == "host_tool_call" {
            assert_eq!(line["toolName"], "devbox_ping");
            for key in ["id", "toolCallId"] {
                assert!(line[key].as_str().is_some_and(|id| !id.is_empty()));
                assert!(!host.host.borrow().iter().any(|old| old[key] == line[key]));
            }
            assert_ne!(line["id"], line["toolCallId"]);
        }
        host.host.borrow_mut().push(line.clone());
        // One that is to wait is answered behind the next one, and alone never.
        if kind != "host_tool_call" || !line["arguments"]["wait"].is_null() {
            if kind == "host_tool_call" {
                held.push(line.clone());
            }
            return Some(Vec::new());
        }
        let mut replies = vec![result_of(line)];
        replies.extend(held.drain(..).map(|call| result_of(&call)));
        Some(replies)
    };
    let hook = Hook {
        extra,
        sent: Some(Box::new(sent)),
        heard: Box::new(heard),
        ..Hook::default()
    };
    let mut live = Live::hooked(place, "f-1", None, hook);
    live.opened();
    if family == Family::Omp {
        // omp-basic-1 shows this order, not whether another order would be rejected.
        let reply = register(&mut live, &seen, definition());
        assert_eq!(reply["success"], true);
        assert_eq!(reply["data"]["toolNames"], json!(["devbox_ping"]));
    }
    (live, seen)
}

/// The answers of one turn.
fn answers(live: &mut Live, word: &str) -> Vec<String> {
    live.say(word);
    let said = common(&live.turn());
    said.iter()
        .filter_map(|line| line.strip_prefix("answer "))
        .map(str::to_owned)
        .collect()
}

fn exe(pid: u64) -> PathBuf {
    std::fs::read_link(format!("/proc/{pid}/exe")).expect("a program")
}

/// Who started the server and what it reads: the table of the plan's Task 11.0.
fn assert_started(family: Family, server: &Value, tool: u64) {
    let parent = server["parent"].as_u64().expect("a parent");
    let stdin = match family {
        Family::Codex | Family::Antigravity => "pipe",
        _ => "socket",
    };
    assert_eq!(server["stdin"], stdin, "{family:?}");
    // The one that started it is also the one that writes to it.
    assert_eq!(server["feeder"], json!([parent]), "{family:?}");
    // With --process-per-session, Antigravity's worker starts the server over a pipe.
    if matches!(family, Family::OpenCode | Family::Antigravity) {
        assert_ne!(parent, tool);
        assert_eq!(server["grandparent"], tool);
        assert_eq!(server["exe"], server["grandExe"]);
        assert_eq!(server["exe"], json!(exe(tool)));
    } else {
        assert_eq!(parent, tool, "{family:?}");
    }
}

/// What a command of the model reads, and whether the tool itself is what started it.
fn assert_shell(family: Family, live: &mut Live) {
    let tool = u64::from(live.child.id());
    let word = "shell: readlink /proc/$$/fd/0; echo $PPID; readlink /proc/$PPID/exe";
    let said = answers(live, word).concat();
    let lines: Vec<&str> = said.lines().collect();
    let [stdin, parent, program] = lines[..] else {
        panic!("{family:?}: {said:?}")
    };
    match family {
        Family::Antigravity => assert!(stdin.starts_with("/dev/pts/"), "{stdin}"),
        _ => assert_eq!(stdin, "/dev/null", "{family:?}"),
    }
    if family == Family::OpenCode {
        assert_ne!(parent, tool.to_string());
        assert_ne!(Path::new(program), exe(tool), "another program");
    } else {
        assert_eq!(parent, tool.to_string(), "{family:?}");
    }
}

fn wait(what: &str, live: &mut Live, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < PATIENCE, "no {what}");
        live.pump(Duration::from_millis(20));
    }
}

#[test]
fn every_tool_calls_its_own_server_alike() {
    for family in ALL {
        let place = Place::new(family);
        let (mut live, seen) = open(&place);
        let tool = u64::from(live.child.id());
        // It is started when the tool is given it, not at the first call.
        if family != Family::Omp {
            wait("server", &mut live, || seen.server().is_some());
        }
        assert_eq!(
            answers(&mut live, "call: ping {}"),
            ["결과: pong"],
            "{family:?}"
        );
        match seen.server() {
            Some(server) => {
                assert_started(family, &server, tool);
                let log = seen.log();
                let init = &log[1]["received"];
                let list = &log[3]["received"];
                assert_eq!(init["method"], "initialize");
                assert_eq!(log[2]["received"]["method"], "notifications/initialized");
                assert_eq!(list["method"], "tools/list");
                if family == Family::Codex {
                    assert_eq!(init["params"]["protocolVersion"], "2025-06-18");
                    assert_eq!(list["params"], json!({"_meta": {"progressToken": 0}}));
                } else if family != Family::Synthetic {
                    assert_eq!(init["params"]["protocolVersion"], "2025-11-25");
                    if family == Family::Antigravity {
                        assert_eq!(list["params"], json!({}));
                    } else {
                        assert!(list.get("params").is_none(), "{family:?}");
                    }
                }
            }
            None => assert_eq!(family, Family::Omp, "no server"),
        }
        assert_eq!(answers(&mut live, "tools"), ["결과: ping"], "{family:?}");
        assert_eq!(
            answers(&mut live, "call: other {}"),
            ["결과: 없음"],
            "{family:?}"
        );
        // Both are out at once, and are answered as their results come.
        let two = r#"calls: [["ping", {"text": "a", "wait": 1}], ["ping", {"text": "b"}]]"#;
        assert_eq!(answers(&mut live, two), ["결과: b\n결과: a"], "{family:?}");
        assert_shell(family, &mut live);
        let server = seen.server();
        drop(live);
        if let Some(pid) = server.and_then(|server| server["pid"].as_u64()) {
            let started = Instant::now();
            while running(pid) {
                assert!(started.elapsed() < PATIENCE, "{family:?}: the server stays");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

#[test]
fn a_missing_server_leaves_the_conversation_open() {
    let place = Place::new(Family::Synthetic);
    let missing = place.home.path().join("missing");
    let hook = Hook {
        sent: Some(Box::new(move |line: &mut Value| {
            if !line["open"].is_object() {
                return false;
            }
            line["open"]["delegate"] = json!({"server":NAME,"program":missing,"arguments":[]});
            true
        })),
        ..Hook::default()
    };
    let mut live = Live::hooked(&place, "f-1", None, hook);
    live.opened();
    assert_eq!(answers(&mut live, "call: ping {}"), ["결과: 없음"]);
    assert_eq!(answers(&mut live, "hello"), ["echo: hello"]);
}

#[test]
fn a_tool_that_was_given_no_server_has_no_tools() {
    for family in ALL {
        let place = Place::new(family);
        let mut live = Live::open(&place, "f-1", None);
        live.opened();
        for word in ["call: ping {}", "tools"] {
            assert_eq!(answers(&mut live, word), ["결과: 없음"], "{family:?}");
        }
    }
}

#[test]
fn a_call_that_is_held_still_hears_a_stop() {
    for family in ALL {
        let place = Place::new(family);
        let (mut live, seen) = open(&place);
        live.say(r#"call: ping {"wait": 30}"#);
        let events = live.until("TurnStarted", |event| {
            matches!(event, Event::TurnStarted { .. })
        });
        let Some(Event::TurnStarted { turn, .. }) = events.last() else {
            unreachable!()
        };
        let turn = turn.clone();
        wait("call", &mut live, || seen.has(family, false));
        let asked = Instant::now();
        live.command(Command::Interrupt { turn });
        let ended = live.turn();
        assert!(asked.elapsed() < Duration::from_secs(1), "{family:?}");
        assert!(
            matches!(
                ended.last(),
                Some(Event::TurnEnded {
                    end: TurnEnd::Interrupted,
                    ..
                })
            ),
            "{family:?}: {ended:?}"
        );
        // What Codex says to a server then is not recorded, so its fake says nothing.
        if family != Family::Codex {
            wait("word of the stop", &mut live, || seen.has(family, true));
        }
    }
}

fn definition() -> Value {
    json!({"name": "devbox_ping", "label": "devbox_ping", "description": "ping",
        "parameters": {"type": "object"}, "loadMode": "essential"})
}

fn register(live: &mut Live, seen: &Seen, tool: Value) -> Value {
    let at = seen.host.borrow().len();
    let id = format!("registration-{at}");
    live.write(&json!({"id": id, "type": "set_host_tools", "tools": [tool]}));
    wait("registration", live, || seen.host.borrow().len() > at);
    let reply = seen.host.borrow()[at].clone();
    assert_eq!(reply["id"], id);
    assert_eq!(reply["command"], "set_host_tools");
    reply
}

#[test]
fn omp_needs_the_offered_definition_and_a_free_name() {
    let place = Place::new(Family::Omp);
    let (mut live, seen) = open(&place);
    for key in ["label", "description", "parameters", "loadMode"] {
        let mut tool = definition();
        tool.as_object_mut().expect("definition").remove(key);
        assert_eq!(register(&mut live, &seen, tool)["success"], false, "{key}");
    }
    for name in ["task", "grep"] {
        let mut tool = definition();
        tool["name"] = name.into();
        assert_eq!(register(&mut live, &seen, tool)["success"], false, "{name}");
    }
}

#[test]
fn dropping_antigravity_reaps_the_shell() {
    let place = Place::new(Family::Antigravity);
    let mut live = Live::open(&place, "f-1", None);
    live.opened();
    let file = place.folder().join("pid");
    live.say("shell: echo $$ > pid; exec sleep 12");
    let pid = || {
        std::fs::read_to_string(&file)
            .ok()?
            .trim()
            .parse::<i32>()
            .ok()
    };
    wait("shell", &mut live, || pid().is_some());
    let pid = pid().expect("pid");
    assert!(running(pid as u64));
    drop(live);
    if running(pid as u64) {
        let _ = rustix::process::kill_process(
            rustix::process::Pid::from_raw(pid).expect("shell pid"),
            rustix::process::Signal::KILL,
        );
        panic!("shell survived shutdown");
    }
    assert!(!Path::new(&format!("/proc/{pid}")).exists(), "not reaped");
}

#[test]
fn malformed_replies_registration_and_cancellation() {
    let status = std::process::Command::new("python3")
        .args(["-B", "-I"])
        .arg(fixtures().join("../tests/words_live/contracts.py"))
        .status()
        .expect("python3");
    assert!(status.success());
}

#[test]
fn a_profile_with_its_own_servers_keeps_them() {
    let place = Place::new(Family::Claude);
    let script = fixtures().join("../tests/words_live/ping.py");
    let log = place.home.path().join("list.jsonl");
    let profile = [
        "--strict-mcp-config",
        r#"--mcp-config={"mcpServers":{"personal":{"command":"user-server"}}}"#,
    ];
    let hook = Hook {
        profile: profile.map(str::to_string).into(),
        delegate: Some(devbox_harness::delegate::Delegate {
            file: None,
            server: NAME.into(),
            program: "python3".into(),
            arguments: vec![
                script.display().to_string(),
                log.display().to_string(),
                "list_targets".into(),
            ],
        }),
        ..Hook::default()
    };
    let mut live = Live::hooked(&place, "f-1", None, hook);
    live.opened();
    let record = place.record();
    let args = record[0]["start"]["args"].as_array().expect("arguments");
    assert_eq!(args[..2], profile);
    assert_eq!(
        args.iter()
            .filter(|arg| arg.as_str().expect("argument").starts_with("--mcp-config="))
            .count(),
        2
    );
    assert_eq!(answers(&mut live, "call: list_targets {}"), ["결과: pong"]);
    assert!(
        place
            .record()
            .iter()
            .any(|entry| entry["line"]["response"]["response"]
                == json!({"behavior":"allow", "updatedInput": {}}))
    );
}

#[test]
fn never_refuses_an_unapproved_call_in_a_restricted_sandbox() {
    // codex-basic-2:44. The server starts, but never receives this call.
    let place = Place::new(Family::Codex);
    let script = fixtures().join("../tests/words_live/ping.py");
    place.set_up(json!({"layers":[{
        "name":{"type":"user","file":place.home.path().join("config.toml")},
        "config":{"approval_policy":"never","sandbox_mode":"workspace-write"}
    }]}));
    let log = place.home.path().join("unapproved.jsonl");
    let arguments = json!([script, log, "start_child"]);
    let hook = Hook {
        sent: Some(Box::new(move |line| {
            if line["method"] != "thread/start" {
                return false;
            }
            let params = &mut line["params"];
            assert_eq!(params["approvalPolicy"], "never");
            assert_eq!(params["sandbox"], "workspace-write");
            params["config"]["mcp_servers"][NAME] =
                json!({"command": "python3", "args": arguments});
            true
        })),
        ..Hook::default()
    };
    let mut live = Live::hooked(&place, "f-1", None, hook);
    live.opened();
    assert_eq!(answers(&mut live, "tools"), ["결과: start_child"]);
    assert_eq!(
        answers(
            &mut live,
            r#"call: start_child {"target":"t1","instruction":"inspect"}"#
        ),
        ["결과: MCP tool call requires approval, but approval policy is never"]
    );
    let messages = std::fs::read_to_string(log).expect("server log");
    assert!(!messages.contains("tools/call"));
}

fn acp_approval(family: Family, option: &str) {
    let place = Place::new(family);
    let script = fixtures().join("../tests/words_live/ping.py");
    let log = place.home.path().join("list.jsonl");
    let hook = Hook {
        delegate: Some(devbox_harness::delegate::Delegate {
            file: None,
            server: NAME.into(),
            program: "python3".into(),
            arguments: vec![
                script.display().to_string(),
                log.display().to_string(),
                "list_targets".into(),
            ],
        }),
        ..Hook::default()
    };
    let mut live = Live::hooked(&place, "f-1", None, hook);
    live.opened();
    assert_eq!(answers(&mut live, "call: list_targets {}"), ["결과: pong"]);
    assert!(
        place
            .record()
            .iter()
            .any(|entry| entry["line"]["result"]["outcome"]
                == json!({"outcome":"selected","optionId":option}))
    );
}

#[test]
fn opencode_asks_once_for_our_tool() {
    acp_approval(Family::OpenCode, "once");
}

#[test]
fn antigravity_asks_to_allow_our_tool() {
    acp_approval(Family::Antigravity, "allow");
}
