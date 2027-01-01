use super::*;

const SERVER: &str = r#"
import sys,json
def send(p):
    print(json.dumps(dict(jsonrpc='2.0',**p)),flush=True)
def read():
    p=json.loads(sys.stdin.readline())
    meta=p['params']['_meta']
    assert meta['io.modelcontextprotocol/protocolVersion']=='2026-07-28'
    assert meta['io.modelcontextprotocol/clientCapabilities']=={}
    assert meta['io.modelcontextprotocol/clientInfo']['name']=='devbox'
    assert p['method'] not in ('initialize','notifications/initialized')
    return p
p=read()
assert p['method']=='server/discover'
def finish(p,**data):
    send({'id':p['id'],'result':dict(resultType='complete',ttlMs=0,cacheScope='private',**data)})
finish(p,supportedVersions=['2026-07-28'],capabilities={'tools':{}},
       _meta={'io.modelcontextprotocol/serverInfo':{'name':'modern','version':'2'}})
pending=None
while True:
    p=read()
    if p['method']=='notifications/cancelled':
        assert p['params']['requestId']==pending['id'] and 'id' not in p
        finish(pending,content=[{'type':'text','text':'late'}])
        pending=None
    elif p['method']=='tools/list':
        assert pending is None
        finish(p,tools=[])
    elif p['params']['name']=='wait':
        pending=p
        open(__file__+'.started','w').close()
    elif p['params']['name']=='more':
        send({'id':p['id'],'result':{'resultType':'input_required','inputRequests':{'private':{}}}})
    elif p['params']['name']=='broken':
        send({'id':p['id'],'result':{},'error':{'code':-32602,'message':'oops'}})
    elif p['params']['name']=='lost':
        sys.exit(0)
    else: raise ValueError()
"#;

async fn fixture(h: &Harness, body: &str) -> Lines {
    let path = h.dir.path().join("modern.py");
    std::fs::write(&path, body).expect("script");
    let cwd = workdir(h).await;
    connect(
        h,
        draft(stdio(path.to_str().expect("path"), Some(&cwd), vec![])),
    )
    .await
    .expect("connect")
}

#[tokio::test]
async fn modern_mcp_stdio_cancel_targets_the_wire_id_and_suppresses_late_responses() {
    let h = Harness::new().await;
    let mut lines = fixture(&h, SERVER).await;
    let hello = ready(&mut lines).await;
    assert_eq!(hello["protocolVersion"], "2026-07-28");
    assert_eq!(hello["serverName"], "modern");
    lines
        .send(json!({"type":"call","id":"work","name":"wait","argumentsJson":"{}"}))
        .await;
    wait_for_marker(&h).await;
    // A duplicate must not settle the original call, trigger another tool, or swallow cancellation.
    lines
        .send(json!({"type":"call","id":"work","name":"broken","argumentsJson":"{}"}))
        .await;
    lines.send(json!({"type":"cancel","id":"work"})).await;
    let event = lines.next(T).await.expect("ack");
    assert_eq!(event, json!({"type":"cancelled","id":"work"}));
    lines
        .send(json!({"type":"list","id":"next","what":"tools","cursor":null}))
        .await;
    let event = lines.next(T).await.expect("next");
    assert_eq!(event["id"], "next");
    assert_eq!(event["type"], "result");
    assert_eq!(
        ask(&mut lines, call("more", "more", "{}")).await["type"],
        "error"
    );
    lines.close();
}

#[tokio::test]
async fn modern_mcp_stdio_stalled_stdin_does_not_block_cancellation() {
    let h = Harness::new().await;
    let mut server = SERVER
        .split("pending=None")
        .next()
        .expect("greeting")
        .to_string();
    server.push_str(
        "import time\nsys.stdin.read(1)\nopen(__file__+'.started','w').close()\ntime.sleep(30)\n",
    );
    let mut lines = fixture(&h, &server).await;
    ready(&mut lines).await;
    let args = json!({"large":"x".repeat(512*1024)}).to_string();
    lines.send(json!(call("slow", "wait", &args))).await;
    wait_for_marker(&h).await;
    lines.send(json!({"type":"cancel","id":"slow"})).await;
    // Part of the line was written. No more data may be sent over the corrupt channel.
    let event = lines
        .next(Duration::from_secs(3))
        .await
        .expect("prompt failure");
    assert_eq!(event["type"], "failed");
    assert_eq!(event["error"]["detail"]["reason"], "closed");
    lines.close();
}

async fn wait_for_marker(h: &Harness) {
    tokio::time::timeout(T, async {
        while !h.dir.path().join("modern.py.started").is_file() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("child received input");
}

#[tokio::test]
async fn modern_mcp_stdio_refuses_a_malformed_reply_and_eof_is_not_a_completed_call() {
    for name in ["broken", "lost"] {
        let h = Harness::new().await;
        let mut lines = fixture(&h, SERVER).await;
        ready(&mut lines).await;
        lines
            .send(json!({"type":"call","id":"work","name":name,"argumentsJson":"{}"}))
            .await;
        let event = lines.next(T).await.expect("reported failure");
        assert!(matches!(event["type"].as_str(), Some("error" | "failed")));
        lines.close();
    }
}

#[tokio::test]
async fn modern_mcp_stdio_known_protocol_error_does_not_retry_with_initialize() {
    let h = Harness::new().await;
    let server = r#"
import sys,json
for line in sys.stdin:
    p=json.loads(line)
    with open('seen','a') as out: out.write(p['method']+'\n')
    data={'error':{'code':-32022,'message':'other version','data':{'supported':['2099-01-01']}}} if p['method']=='server/discover' else {'result':{'protocolVersion':'2025-11-25','serverInfo':{'name':'fallback','version':'1'},'capabilities':{}}}
    print(json.dumps(dict(jsonrpc='2.0',id=p['id'],**data)),flush=True)
"#;
    let mut lines = fixture(&h, server).await;
    let next = lines.next(T).await.expect("failure");
    assert_eq!(next["type"], "failed");
    assert_eq!(next["error"]["detail"]["reason"], "protocol_version");
    let _ = lines.all(T).await;
    assert_eq!(
        std::fs::read_to_string(h.dir.path().join("work/seen")).expect("probe observed"),
        "server/discover\n"
    );
}

#[tokio::test]
async fn modern_mcp_stdio_legacy_timeout_handshake_accepts_2025_11_25_once() {
    let h = Harness::new().await;
    let server = r#"
import sys,json
def read():return json.loads(sys.stdin.readline())
assert read()['method']=='server/discover'
p=read()
assert p['method']=='initialize' and p['params']['protocolVersion']=='2025-11-25'
print(json.dumps({'jsonrpc':'2.0','id':p['id'],'result':{'protocolVersion':'2025-11-25','serverInfo':{'name':'old','version':'1'},'capabilities':{}}}),flush=True)
assert read()['method']=='notifications/initialized'
p=read()
assert p['method']=='tools/list' and '_meta' not in p['params']
print(json.dumps({'jsonrpc':'2.0','id':p['id'],'result':{'tools':[]}}),flush=True)
"#;
    let mut lines = fixture(&h, server).await;
    assert_eq!(ready(&mut lines).await["protocolVersion"], "2025-11-25");
    lines
        .send(json!({"type":"list","id":"list","what":"tools","cursor":null}))
        .await;
    assert_eq!(lines.next(T).await.expect("result")["type"], "result");
    lines.close();
}
