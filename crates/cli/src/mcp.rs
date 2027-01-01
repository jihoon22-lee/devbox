//! Minimal newline-framed MCP stdio server, with write access disabled by default.
pub(crate) mod input;
pub(crate) mod negotiation;
mod notes;
mod output;
pub(crate) mod protocol;
mod runs;
mod tools;
use crate::client::Client;
use devbox_core::Paths;
use input::{Input, Line};
use negotiation::{Action, Session, Target};
use output::Output;
use protocol::*;
use std::{collections::VecDeque, io};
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
    let mut channel = Channel {
        input: Input::stdin(input::MAX_LINE, input::Overflow::Drain)?,
        output: Output::stdout()?,
        session: Session::default(),
        queue: VecDeque::new(),
        write: server.write,
    };
    match channel.serve(&mut server).await {
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        result => Ok(result?),
    }
}
struct Server {
    paths: Paths,
    write: bool,
    client: Option<Client>,
}
const MAX_CALLS: usize = 8;

struct Channel {
    input: Input,
    output: Output,
    session: Session,
    queue: VecDeque<(Target, CallParams)>,
    write: bool,
}

impl Channel {
    // Keep the daemon client and mutation order serial, but read stdio cancellation,
    // discovery and duplicate IDs even while a daemon request is in flight.
    async fn serve(&mut self, server: &mut Server) -> io::Result<()> {
        let mut eof = false;
        loop {
            let Some((target, call)) = self.queue.pop_front() else {
                if eof {
                    return Ok(());
                }
                let Some(line) = self.input.next().await? else {
                    return Ok(());
                };
                self.receive(line, None).await?;
                continue;
            };
            let result = {
                let operation = server.call_tool(call);
                tokio::pin!(operation);
                loop {
                    tokio::select! {
                        result = &mut operation => break Some(result),
                        line = self.input.next(), if !eof => {
                            let Some(line) = line? else {
                                eof = true;
                                continue;
                            };
                            if self.receive(line, Some(&target)).await? {
                                break None;
                            }
                        }
                    }
                }
            };
            if let Some(result) = result {
                self.output.send(target.answer(result)).await?;
            } else {
                // Closing this one active exchange can stop pending reads. A daemon
                // mutation might already have committed. Never replay it or send a reply.
                server.client = None;
            }
        }
    }

    /// True only for cancellation of the active operation.
    async fn receive(&mut self, line: Line, active: Option<&Target>) -> io::Result<bool> {
        let action = match line {
            Line::Oversized => Action::Send(Reply::error(None, ErrorKind::Parse.into())),
            Line::Message(line) => self.session.receive(
                &line,
                |id| {
                    active.is_some_and(|t| t.matches(id))
                        || self.queue.iter().any(|(t, _)| t.matches(id))
                },
                None,
                || tools::list(self.write),
            ),
        };
        match action {
            Action::Ignore => {}
            Action::Send(reply) => self.output.send(reply).await?,
            Action::Cancel(id) => {
                if active.is_some_and(|target| target.matches(&id)) {
                    return Ok(true);
                }
                self.queue.retain(|(target, _)| !target.matches(&id));
            }
            Action::Call(target, call) => {
                if self.queue.len() + usize::from(active.is_some()) >= MAX_CALLS {
                    self.output
                        .send(target.answer(Ok(ToolResult::error(
                            "처리를 기다리는 요청이 많습니다. 이전 요청의 결과를 기다려 주세요.",
                        ))))
                        .await?;
                } else {
                    self.queue.push_back((target, call));
                }
            }
        }
        Ok(false)
    }
}
