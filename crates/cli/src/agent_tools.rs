//! Private MCP server for a single host. No daemon connection or Devbox configuration.
use crate::mcp::{
    input::{Input, Line, Overflow},
    protocol::*,
    tool,
};
use devbox_agents::delegation::{MAX_ASK, MAX_ASKS};
use devbox_harness::{
    ask_wire::{ASK_PROTOCOL, FromServer, InputKind, ToServer},
    delegate::{INSTRUCTIONS, TOOLS},
    wire::{read_frame, write_frame},
};
use serde_json::value::RawValue;
use std::{io, path::Path, process::ExitCode, time::Duration};
use tokio::{
    net::{UnixStream, unix::OwnedWriteHalf},
    time::timeout,
};

const MAX_LINE: usize = 8 * 1024 * 1024;
// A partial write cannot be retried safely. End the exchange if the peer stops draining.
const WRITE_LIMIT: Duration = Duration::from_secs(2);

pub fn run(socket: &Path) -> ExitCode {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
    else {
        return ExitCode::FAILURE;
    };
    let result = runtime.block_on(serve(socket));
    // Tokio stdout uses a blocking worker. This private process is exiting,
    // so never join a worker that may still be blocked in the kernel.
    runtime.shutdown_background();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn input_kind() -> InputKind {
    let Ok(stat) = nix::sys::stat::fstat(io::stdin()) else {
        return InputKind::Other;
    };
    match stat.st_mode & libc::S_IFMT {
        libc::S_IFIFO => InputKind::Pipe,
        libc::S_IFSOCK => socket_peer().map_or(InputKind::Other, |peer| InputKind::Socket { peer }),
        _ => InputKind::Other,
    }
}

#[allow(unsafe_code)]
fn socket_peer() -> Option<u32> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: cred is writable for len bytes and len lives through getsockopt.
    let result = unsafe {
        libc::getsockopt(
            libc::STDIN_FILENO,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            std::ptr::from_mut(&mut cred).cast(),
            &mut len,
        )
    };
    (result == 0 && len as usize == size_of::<libc::ucred>() && cred.pid > 0)
        .then_some(cred.pid as u32)
}

async fn connect(path: &Path) -> Option<UnixStream> {
    let mut host = UnixStream::connect(path).await.ok()?;
    let hello = FromServer::Hello {
        protocol: ASK_PROTOCOL,
        input: input_kind(),
    };
    write_frame(&mut host, &hello, &[]).await.ok()?;
    match read_frame(&mut host).await.ok()? {
        Some((ToServer::Welcome, _)) => Some(host),
        _ => None,
    }
}

async fn serve(path: &Path) -> anyhow::Result<()> {
    let mut input = Input::stdin(MAX_LINE, Overflow::Stop)?;
    let host = timeout(Duration::from_secs(5), connect(path))
        .await
        .ok()
        .flatten();
    let (mut read, write) = host.map(UnixStream::into_split).unzip();
    let mut server = Server {
        write,
        calls: Vec::new(),
        next: 1,
    };
    loop {
        // read_frame may already have consumed part of a frame when stdin wins.
        let answer = async {
            match &mut read {
                Some(host) => read_frame(host).await,
                None => std::future::pending().await,
            }
        };
        tokio::pin!(answer);
        loop {
            tokio::select! {
                frame = &mut answer => {
                    let Ok(Some((ToServer::Answer { id, error }, body))) = frame else {
                        return Ok(());
                    };
                    let Ok(result) = timeout(WRITE_LIMIT, server.answer(id, error, body)).await else {
                        return Ok(());
                    };
                    result?;
                    break;
                }
                line = input.next() => {
                    let Some(Line::Message(line)) = line? else { return Ok(()) };
                    let Ok(result) = timeout(WRITE_LIMIT, server.handle(&line)).await else {
                        return Ok(());
                    };
                    result?;
                }
            }
        }
    }
}

struct Call {
    number: u64,
    request: Box<RawValue>,
}

struct Server {
    write: Option<OwnedWriteHalf>,
    calls: Vec<Call>,
    next: u64,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cancelled {
    request_id: Box<RawValue>,
}

fn same_id(left: &RawValue, right: &RawValue) -> bool {
    // Keep integer IDs exact and compare string IDs after decoding JSON escapes.
    left.get() == right.get()
        || matches!((left.get(), right.get()), ("0", "-0") | ("-0", "0"))
        || matches!(
            (serde_json::from_str::<String>(left.get()), serde_json::from_str::<String>(right.get())),
            (Ok(a), Ok(b)) if a == b
        )
}

impl Server {
    async fn handle(&mut self, line: &[u8]) -> anyhow::Result<()> {
        let request = match Request::parse(line) {
            Ok(request) => request,
            Err(error) => return Ok(Reply::error(None, error.into()).write().await?),
        };
        let raw = request.params.as_deref();
        let RequestId::Present(id) = request.id else {
            if request.method == "notifications/cancelled"
                && let Ok(cancel) = params::<Cancelled>(raw)
                && let Some(index) = self
                    .calls
                    .iter()
                    .position(|call| same_id(&call.request, &cancel.request_id))
                && let Some(host) = &mut self.write
            {
                let id = self.calls.swap_remove(index).number;
                write_frame(host, &FromServer::Cancel { id }, &[]).await?;
            }
            return Ok(());
        };
        // A second reply, even a refusal for a different method, could be
        // mistaken for the outcome of a start that is still pending.
        if self.calls.iter().any(|call| same_id(&call.request, &id)) {
            return Ok(());
        }
        let accepted = self.write.is_some();
        let result = match request.method.as_str() {
            "initialize" => initialize(raw, accepted.then_some(INSTRUCTIONS)),
            "tools/list" => list(raw, accepted),
            "tools/call" => match params::<CallParams>(raw) {
                Ok(call) => return self.call(id, call).await,
                Err(error) => Err(error),
            },
            _ => Err(ErrorKind::MethodNotFound.into()),
        };
        Reply::result(id, result).write().await?;
        Ok(())
    }

    async fn call(&mut self, request: Box<RawValue>, call: CallParams) -> anyhow::Result<()> {
        let arguments = call.arguments.as_deref().map_or("{}", RawValue::get);
        let refusal = if self.write.is_none() {
            "Delegation is switched off for this conversation. Do not try again; tell the user."
        } else if !TOOLS.iter().any(|tool| tool.name == call.name) {
            "Unknown delegation tool."
        } else if arguments.len() > MAX_ASK {
            &format!("The arguments exceed {} KiB.", MAX_ASK / 1024)
        } else if self.calls.len() >= MAX_ASKS {
            "Too many calls are waiting. Wait for one of them."
        } else {
            let id = self.next;
            self.next += 1;
            let header = FromServer::Call {
                id,
                name: call.name,
            };
            if let Some(host) = &mut self.write {
                write_frame(host, &header, arguments.as_bytes()).await?;
                self.calls.push(Call {
                    number: id,
                    request,
                });
            }
            return Ok(());
        };
        Reply::result(request, encode(ToolResult::error(refusal)))
            .write()
            .await?;
        Ok(())
    }

    async fn answer(&mut self, id: u64, error: bool, body: Vec<u8>) -> anyhow::Result<()> {
        let Some(index) = self.calls.iter().position(|call| call.number == id) else {
            return Ok(());
        };
        let call = self.calls.swap_remove(index);
        let result = ToolResult::text(String::from_utf8(body)?, error);
        Reply::result(call.request, encode(result)).write().await?;
        if let Some(host) = &mut self.write {
            write_frame(host, &FromServer::Told { id }, &[]).await?;
        }
        Ok(())
    }
}

fn list(raw: Option<&RawValue>, accepted: bool) -> Result<Box<RawValue>, RpcError> {
    if raw.is_some() {
        let _: ListParams = params(raw)?;
    }
    let tools = if accepted {
        TOOLS
            .iter()
            .map(|t| tool(t.name, t.description, t.fields))
            .collect()
    } else {
        Vec::new()
    };
    encode(ToolList { tools })
}
