//! Minimal newline-framed MCP stdio server, with write access disabled by default.
pub(crate) mod input;
mod notes;
pub(crate) mod protocol;
mod runs;
mod tools;
use crate::client::Client;
use devbox_core::Paths;
use input::{Input, Line};
use protocol::*;
pub(crate) use tools::tool;

pub async fn run() -> anyhow::Result<()> {
    let paths = crate::paths()?;
    // A broken `[mcp]` (or config file) leaves write access off; the rest still loads.
    let config = devbox_core::config::load_lenient(&paths).config;
    let mut server = Server {
        paths,
        write: config.mcp.write,
        client: None,
    };
    let mut input = Input::stdin(input::MAX_LINE, input::Overflow::Drain)?;
    while let Some(line) = input.next().await? {
        let reply = match line {
            Line::Oversized => Some(Reply::error(None, ErrorKind::Parse.into())),
            Line::Message(line) => server.handle(&line).await,
        };
        if let Some(reply) = reply {
            reply.write().await?;
        }
    }
    Ok(())
}
struct Server {
    paths: Paths,
    write: bool,
    client: Option<Client>,
}
impl Server {
    async fn handle(&mut self, line: &[u8]) -> Option<Reply> {
        let request = match Request::parse(line) {
            Ok(request) => request,
            Err(error) => return Some(Reply::error(None, error.into())),
        };
        // MCP tool calls are requests, never notifications. Ignore ID-less
        // messages before dispatch so they cannot trigger a mutation.
        let RequestId::Present(id) = request.id else {
            return None;
        };
        let result = self
            .dispatch(&request.method, request.params.as_deref())
            .await;
        Some(Reply::result(id, result))
    }
    async fn dispatch(
        &mut self,
        method: &str,
        raw: Option<&serde_json::value::RawValue>,
    ) -> Result<Box<serde_json::value::RawValue>, RpcError> {
        match method {
            "initialize" => initialize(raw, None),
            "tools/list" => {
                if raw.is_some() {
                    let _: ListParams = params(raw)?;
                }
                encode(ToolList {
                    tools: tools::list(self.write),
                })
            }
            "tools/call" => {
                let call: CallParams = params(raw)?;
                let result = self.call_tool(call).await?;
                encode(result)
            }
            _ => Err(ErrorKind::MethodNotFound.into()),
        }
    }
}
