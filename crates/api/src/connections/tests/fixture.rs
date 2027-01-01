use super::*;
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{Request, Response, body::Incoming, server::conn::http1, service::service_fn};
use hyper_util::rt::TokioIo;
use std::convert::Infallible;

pub(super) const TOKEN: &str = "fixture-access-5872129";

pub(super) struct Peer {
    pub endpoint: String,
    pub log: Arc<Mutex<Vec<Value>>>,
    pub read_only: Arc<std::sync::atomic::AtomicBool>,
    pub scenario: Arc<std::sync::atomic::AtomicU8>,
    server: tokio::task::JoinHandle<()>,
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Peer {
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("owned peer");
        let endpoint = format!("http://{}/work", listener.local_addr().expect("address"));
        let log: Arc<Mutex<Vec<Value>>> = Arc::default();
        let read_only = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let scenario = Arc::new(std::sync::atomic::AtomicU8::new(0));
        let (local, notes, mode, flag) = (
            endpoint.clone(),
            log.clone(),
            read_only.clone(),
            scenario.clone(),
        );
        let server = tokio::spawn(async move {
            let mut clients = tokio::task::JoinSet::new();
            while let Ok((socket, _)) = listener.accept().await {
                let (local, notes, mode, flag) =
                    (local.clone(), notes.clone(), mode.clone(), flag.clone());
                clients.spawn(async move{
                    let serve=service_fn(move|request:Request<Incoming>|{
                        let (local,notes,mode,flag)=(local.clone(),notes.clone(),mode.clone(),flag.clone());
                        async move{
                            let (head,body)=request.into_parts();
                            let raw=body.collect().await.expect("body").to_bytes();
                            let payload:Value=serde_json::from_slice(&raw).unwrap_or(Value::Null);
                            let authorized=head.headers.get("authorization").is_some_and(|v|v==format!("Bearer {TOKEN}").as_str());
                            let scenario=flag.load(std::sync::atomic::Ordering::SeqCst);
                            if scenario==7{
                                flag.store(8,std::sync::atomic::Ordering::SeqCst);
                                while flag.load(std::sync::atomic::Ordering::SeqCst)==8{
                                    tokio::time::sleep(Duration::from_millis(2)).await;
                                }
                            }
                            let (kind,body)=match head.method.as_str(){
                                "GET"=>("application/json",json!({
                                    "name":"Owned","description":if scenario==7{"new-sensitive-value-0"}else{"test"},"version":"1",
                                    "capabilities":{"readOnly":mode.load(std::sync::atomic::Ordering::SeqCst)},
                                    "supportedInterfaces":[{"url":local,"protocolBinding":"JSONRPC","protocolVersion":"1.0"}],
                                    "skills":[{"id":"dev","name":"run","description":"test","tags":["code"]}],
                                    "defaultInputModes":["text/plain"],"defaultOutputModes":["text/plain"]
                                }).to_string()),
                                "OPTIONS"=>("text/plain",String::new()),
                                _ if payload.get("runId").is_some()=>{
                                    notes.lock().expect("log").push(payload.clone());
                                    if payload["messages"][0]["content"]=="hold"{
                                        std::future::pending::<()>().await;
                                    }
                                    let events=[
                                        json!({"type":"RUN_STARTED","runId":payload["runId"],"threadId":payload["threadId"]}),
                                        json!({"type":"TEXT_MESSAGE_START","messageId":"m","role":"assistant"}),
                                        json!({"type":"TEXT_MESSAGE_CONTENT","messageId":"m","delta":format!("response {TOKEN}")}),
                                        json!({"type":"TEXT_MESSAGE_END","messageId":"m"}),
                                        json!({"type":"RUN_FINISHED","runId":payload["runId"],"threadId":payload["threadId"]}),
                                    ];
                                    ("text/event-stream",events.into_iter().map(|e|format!("data: {e}\n\n")).collect())
                                }
                                _=>{
                                    let mut log=notes.lock().expect("log");
                                    log.push(payload.clone());
                                    let response=match payload["method"].as_str(){
                                        Some("ListTasks")=>json!({"jsonrpc":"2.0","id":payload["id"],"result":{
                                            "pageSize":1,"totalSize":1,"nextPageToken":"","tasks":[{"id":"q","metadata":{"title":"new-sensitive-value-2"},"status":{"state":"TASK_STATE_COMPLETED"}}]}}).to_string(),
                                        Some("GetTask")=>{
                                            let sent=log.iter().find(|p|p["method"]=="SendMessage");
                                            let mut out=json!({"id":"q","contextId":"thread","status":{"state":"TASK_STATE_INPUT_REQUIRED"}});
                                            if scenario==1 {
                                                out["status"]["message"]=json!({"messageId":"new-question","role":"ROLE_AGENT","taskId":"q","contextId":"thread","parts":[{"text":"different input requested"}]});
                                            }
                                            if (4..=6).contains(&scenario){
                                                let key=if scenario==6{"request-two"}else{"request-one"};
                                                out["status"]["message"]=json!({"messageId":key,"role":"ROLE_AGENT","taskId":"q","contextId":"thread","parts":[{"data":{"choice":"yes"}}]});
                                                if scenario==4{
                                                    out["history"]=json!([{"messageId":"prior","role":"ROLE_AGENT","parts":[{"text":"old text"}]}]);
                                                }
                                            }
                                            if scenario==7{
                                                out["status"]["message"]=json!({"messageId":"later","role":"ROLE_AGENT","parts":[{"text":"new-sensitive-value-1"}]});
                                            }
                                            if scenario==2{out["contextId"]=json!("another-thread");}
                                            if scenario==10 && sent.is_some() {
                                                out["status"]["state"]=json!("TASK_STATE_WORKING");
                                            }
                                            if let Some(sent)=sent && scenario==0{
                                                let id=&sent["params"]["message"]["messageId"];
                                                out["status"]["state"]=json!("TASK_STATE_COMPLETED");
                                                out["history"]=json!([{"messageId":id,"role":"ROLE_USER","taskId":"q","contextId":"thread","parts":[{"text":"hidden instruction"}]}]);
                                                out["artifacts"]=json!([{"artifactId":"a","parts":[{"text":format!("answer {TOKEN}")}]}]);
                                            }
                                            json!({"jsonrpc":"2.0","id":payload["id"],"result":out}).to_string()
                                        }
                                        Some("SendMessage") if scenario==10=>json!({"jsonrpc":"2.0","id":payload["id"],"result":{"task":{"id":"q","contextId":"thread","status":{"state":"TASK_STATE_WORKING"}}}}).to_string(),
                                        Some("CancelTask") if scenario==10=>json!({"jsonrpc":"2.0","id":payload["id"],"result":{"id":"q","contextId":"thread","status":{"state":"TASK_STATE_CANCELED"}}}).to_string(),
                                        // A valid POST was received but its response was lost.
                                        Some("SendMessage")=>String::new(),
                                        _=>json!({"jsonrpc":"2.0","id":payload["id"],"error":{"code":-32601,"message":"unsupported"}}).to_string(),
                                    };
                                    ("application/json",response)
                                }
                            };
                            Ok::<_,Infallible>(Response::builder().status(if authorized{200}else{401})
                                .header("Content-Type",kind).body(Full::new(Bytes::from(body))).expect("response"))
                        }
                    });
                    let _=http1::Builder::new().serve_connection(TokioIo::new(socket),serve).await;
                });
            }
        });
        Self {
            endpoint,
            log,
            read_only,
            scenario,
            server,
        }
    }
}
