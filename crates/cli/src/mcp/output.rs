//! A blocked stdout pipe must not pin shutdown of the CLI's Tokio runtime. There is
//! only one writer, and no further work starts until it confirms the previous line.
use super::protocol::Reply;
use std::{
    fs::File,
    io::{self, Write},
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};

type Line = (Reply, oneshot::Sender<io::Result<()>>);

pub(super) struct Output(mpsc::Sender<Line>);

fn closed() -> io::Error {
    io::ErrorKind::BrokenPipe.into()
}

impl Output {
    pub(super) fn stdout() -> io::Result<Self> {
        let mut writer = File::from(nix::unistd::dup(io::stdout())?);
        let (out, mut incoming) = mpsc::channel::<Line>(1);
        std::thread::Builder::new()
            .name("mcp-output".into())
            .spawn(move || {
                while let Some((reply, done)) = incoming.blocking_recv() {
                    let result = reply.bytes().and_then(|bytes| writer.write_all(&bytes));
                    if done.send(result).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self(out))
    }

    pub(super) async fn send(&self, reply: Reply) -> io::Result<()> {
        // Never retry a partially written JSON-RPC response.
        tokio::time::timeout(Duration::from_secs(2), async {
            let (done, ack) = oneshot::channel();
            self.0.send((reply, done)).await.map_err(|_| closed())?;
            ack.await.map_err(|_| closed())?
        })
        .await
        .map_err(|_| closed())?
    }
}
