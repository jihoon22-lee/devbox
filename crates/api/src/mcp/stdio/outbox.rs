//! Pump one cancel-safe pipe write at a time from the receive loop. A client
//! cancellation must stay observable even when the server stops reading stdin.
use crate::ApiError;
use serde_json::Value;
use std::collections::VecDeque;
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::time::{Duration, Instant, timeout_at};

const OUTBOX_BYTES: usize = 8 * 1024 * 1024;
const WRITE_LIMIT: Duration = Duration::from_secs(5);
struct Frame {
    rpc: Option<i64>,
    bytes: Vec<u8>,
    offset: usize,
    deadline: Instant,
}

#[derive(Default)]
pub(super) struct Outbox(VecDeque<Frame>);

impl Outbox {
    pub(super) fn push(&mut self, message: &Value) -> Result<(), ApiError> {
        let mut bytes = serde_json::to_vec(message).map_err(|_| ApiError::mcp("encode"))?;
        bytes.push(b'\n');
        if self.0.len() >= super::super::MAX_PENDING + 2
            || self.0.iter().map(|p| p.bytes.len()).sum::<usize>() + bytes.len() > OUTBOX_BYTES
        {
            return Err(crate::validate::too_large(OUTBOX_BYTES));
        }
        // A reply to a server ping may use the same ID as an unrelated outgoing call.
        let rpc = if message["method"].is_string() {
            message["id"].as_i64()
        } else {
            None
        };
        self.0.push_back(Frame {
            rpc,
            bytes,
            offset: 0,
            deadline: Instant::now() + WRITE_LIMIT,
        });
        Ok(())
    }

    pub(super) fn pending(&self, rpc: i64) -> bool {
        self.0.iter().any(|p| p.rpc == Some(rpc))
    }

    pub(super) fn withdraw(&mut self, rpc: i64) -> Result<bool, ApiError> {
        let Some(at) = self.0.iter().position(|p| p.rpc == Some(rpc)) else {
            return Ok(false);
        };
        // A partial line cannot be skipped or followed by another frame. Fail the connection.
        if self.0[at].offset != 0 {
            return Err(ApiError::mcp("closed"));
        }
        self.0.remove(at);
        Ok(true)
    }

    pub(super) async fn write(
        &mut self,
        pipe: &mut (impl AsyncWrite + Unpin),
    ) -> Result<(), ApiError> {
        let Some(front) = self.0.front_mut() else {
            return std::future::pending().await;
        };
        if Instant::now() >= front.deadline {
            return Err(ApiError::network("timeout"));
        }
        let n = timeout_at(front.deadline, pipe.write(&front.bytes[front.offset..]))
            .await
            .map_err(|_| ApiError::network("timeout"))?
            .map_err(|_| ApiError::mcp("closed"))?;
        if n == 0 {
            return Err(ApiError::mcp("closed"));
        }
        front.offset += n;
        if front.offset == front.bytes.len() {
            self.0.pop_front();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::io::AsyncReadExt;

    #[tokio::test(start_paused = true)]
    async fn slow_pipes_cannot_extend_the_time_limit_or_grow_an_unbounded_queue() {
        let mut out = Outbox::default();
        let (mut writer, _reader) = tokio::io::duplex(1);
        let request = json!({"id":7,"method":"tools/call"});
        out.push(&request).expect("enqueue");
        out.write(&mut writer).await.expect("first byte");
        assert!(out.write(&mut writer).await.is_err());
        let mut queued = Outbox::default();
        for _ in 0..super::super::super::MAX_PENDING + 2 {
            queued.push(&request).expect("bounded");
        }
        assert!(queued.push(&request).is_err());
    }

    #[tokio::test]
    async fn withdrawal_preserves_unsent_order_and_never_appends_after_a_partial_line() {
        let mut out = Outbox::default();
        let (mut writer, mut reader) = tokio::io::duplex(16);
        let ping = json!({"id":2});
        out.push(&ping).expect("ping reply");
        for id in [1, 2] {
            out.push(&json!({"id":id,"method":"tools/call"}))
                .expect("enqueue");
        }
        assert!(out.withdraw(2).expect("unsent"));
        assert!(!out.pending(2));
        out.write(&mut writer).await.expect("reply");
        let mut received = [0; 9];
        reader.read_exact(&mut received).await.expect("read reply");
        assert_eq!(&received, b"{\"id\":2}\n");
        out.write(&mut writer).await.expect("first chunk");
        assert!(out.pending(1));
        assert!(out.withdraw(1).is_err());
    }
}
