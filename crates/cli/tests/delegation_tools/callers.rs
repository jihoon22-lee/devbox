//! Negative admission cases, all inside the same owned synthetic fixture.
use super::*;

async fn refused_by_host(app: &Client, id: &str, n: usize) {
    let rows = items_when(app, id, |rows| notices(rows, "askerRefused").len() >= n).await;
    assert_eq!(notices(&rows, "askerRefused").len(), n);
}

#[tokio::test]
async fn only_the_tool_itself_is_heard() {
    let mut chat = configured();
    // Keep the real server out of the way. Each denial must come from
    // checking the caller, even when the place is free.
    chat.write_script(json!([{"on":"words","late":chat.folder.join("later"),"sync":true}]));
    let (app, id) = open(&mut chat, "ready").await;
    state(&app, &id, "idle").await;
    let program = server(&chat, &id);
    let path = socket(&chat, &id);
    let call = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
        "name":"start_child","arguments":{"target":"t1","instruction":"never"}}});
    fs::write(chat.folder.join("request"), format!("{call}\n")).expect("fixture request");
    let shell = |cmd: String| format!("shell: {cmd}");
    let from_file = shell(format!("exec {program} < request"));
    let result = word(&app, &id, &from_file).await;
    assert!(result.contains("switched off"), "{result}");
    refused_by_host(&app, &id, 1).await;
    link(&app, &id, "missing").await;
    let _ = word(&app, &id, &shell(format!("exec {program} </dev/null"))).await;
    let result = word(
        &app,
        &id,
        &shell(format!(
            "mkfifo fifo; cat request >fifo & exec {program} <fifo"
        )),
    )
    .await;
    assert!(result.contains("switched off"), "{result}");
    let pair = r#"import os,socket,sys
a,b=socket.socketpair()
a.sendall(open("request","rb").read())
a.shutdown(socket.SHUT_WR)
os.dup2(b.fileno(),0)
os.execv(sys.argv[1],sys.argv[1:])"#;
    let result = word(
        &app,
        &id,
        &shell(format!(
            "exec python3 -c {} {program}",
            devbox_core::sh_quote(pair)
        )),
    )
    .await;
    assert!(result.contains("switched off"), "{result}");
    refused_by_host(&app, &id, 1).await;
    let result = word(
        &app,
        &id,
        &shell(format!("printf '%s\\n' '{}' | {program}", call)),
    )
    .await;
    assert!(result.contains("switched off"), "{result}");
    refused_by_host(&app, &id, 2).await;
    let other = r#"import subprocess,sys
subprocess.run(sys.argv[1:],input=open("request","rb").read(),check=True)"#;
    let second = shell(format!(
        "exec python3 -c {} {program}",
        devbox_core::sh_quote(other)
    ));
    assert!(word(&app, &id, &second).await.contains("switched off"));
    let direct = r#"import socket,sys,struct
s=socket.socket(socket.AF_UNIX)
s.connect(sys.argv[1])
hello=b'{"type":"hello","protocol":1,"input":{"kind":"pipe"}}'
s.sendall(struct.pack("<II",len(hello),0)+hello)
s.recv(128)"#;
    word(
        &app,
        &id,
        &shell(format!(
            "exec python3 -c {} {}",
            devbox_core::sh_quote(direct),
            devbox_core::sh_quote(path.to_str().expect("socket path"))
        )),
    )
    .await;
    refused_by_host(&app, &id, 3).await;
    assert_eq!(chat.tools().len(), 1);
    let tool = chat.tools()[0];
    let b = chat.start(&app, "ready").await;
    state(&app, &b, "idle").await;
    assert!(word(&app, &b, &from_file).await.contains("switched off"));
    let command = format!("{second} < /proc/{tool}/fd/0");
    assert!(word(&app, &b, &command).await.contains("switched off"));
    assert!(chat.query("SELECT call FROM agents_calls").await.is_empty());
    assert!(
        chat.query("SELECT state FROM agents_children")
            .await
            .is_empty()
    );
    assert_eq!(children(&app, &id).await["used"], 0);
    assert_eq!(chat.query("SELECT id FROM agents_tasks").await.len(), 2);
    // Only the original tool starts the child. The child has no server of its own.
    fs::write(chat.folder.join("later"), "").expect("open the server gate");
    link(&app, &id, "on").await;
    let started = word(&app, &id, &begin("ready")).await;
    assert!(started.contains("Started child-1"), "{started}");
    let worker = child(&app, &id, 1).await;
    state(&app, &worker, "idle").await;
    assert!(
        word(&app, &worker, &from_file)
            .await
            .contains("switched off")
    );
    calls(&chat, "told", 1).await;
    assert_eq!(children(&app, &id).await["used"], 1);
    assert_eq!(notices(&items(&app, &id).await, "askerRefused").len(), 3);
}

#[tokio::test]
async fn a_free_socket_rejects_each_foreign_caller_with_normal_input() {
    for who in ["other", "child", "shell"] {
        let mut chat = configured();
        let entry = chat.folder.join("entry.json");
        let late = chat.folder.join("later");
        chat.write_script(
            json!([{"on":"words","sync":true,"child":true,"late":late,"otherServer":entry}]),
        );
        let (app, id) = open(&mut chat, "ready").await;
        state(&app, &id, "idle").await;
        fs::write(&entry,json!({"devbox_delegate_test":{"command":env!("CARGO_BIN_EXE_devbox"),"args":["agent-tools",socket(&chat,&id)]}}).to_string()).expect("server entry");
        let used = usize::from(who == "child");
        let caller = match who {
            "other" => chat.start(&app, "ready").await,
            "child" => {
                fs::write(&late, "").expect("start legitimate server");
                link(&app, &id, "on").await;
                assert!(
                    word(&app, &id, &begin("ready"))
                        .await
                        .contains("Started child-1")
                );
                let child = child(&app, &id, 1).await;
                state(&app, &child, "idle").await;
                calls(&chat, "told", 1).await;
                let mut events = app.subscribe("agents.changed").await.expect("left");
                kill(chat.processes("agent-tools"));
                changed(&mut events, &id).await;
                child
            }
            _ => id.clone(),
        };
        state(&app, &caller, "idle").await;
        assert!(chat.processes("agent-tools").is_empty());
        if who == "shell" {
            let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"start_child","arguments":{"target":"t1","instruction":"never"}}});
            let cmd = format!(
                "shell: exec python3 -c {} {}",
                devbox_core::sh_quote(&format!(
                    "import socket, subprocess, sys\na,b=socket.socketpair()\np=subprocess.Popen(sys.argv[1:],stdin=b,stdout=b)\nb.close()\na.sendall(b'{request}\\n')\na.shutdown(socket.SHUT_WR)\nprint(a.recv(4096))\np.wait()"
                )),
                server(&chat, &id)
            );
            assert!(word(&app, &id, &cmd).await.contains("switched off"));
        } else {
            assert_eq!(word(&app, &caller, &begin("never")).await, "결과: 없음");
        }
        refused_by_host(&app, &id, 1).await;
        assert_eq!(
            chat.query("SELECT call FROM agents_calls").await.len(),
            used
        );
        assert_eq!(children(&app, &id).await["used"], used);
        fs::write(late, "").expect("legitimate server");
        assert!(
            word(&app, &id, "call: list_targets {}")
                .await
                .contains("startsLeft")
        );
        calls(&chat, "told", used + 1).await;
    }
}
