use crate::model::*;
use tokio::sync::mpsc;

/// Sends chunks as soon as they exist (a held-back chunk would reach the screen,
/// and a closed stream would stop the walk, only after the next one). A scope
/// known at once (notes, files) marks its last chunk `truncated`; the code scope,
/// found while walking, ends with an empty chunk carrying `truncated`. The
/// stream's last chunk has `done`.
pub(super) struct Chunks {
    pub(super) out: mpsc::Sender<SearchChunk>,
    pub(super) rev: String,
}
impl Chunks {
    pub(super) async fn send(
        &self,
        scope: Scope,
        items: Vec<SearchHit>,
        truncated: bool,
        done: bool,
        warnings: &[SearchWarning],
    ) -> bool {
        let chunk = SearchChunk {
            scope,
            rev: self.rev.clone(),
            items,
            done,
            truncated,
            warnings: warnings.to_vec(),
        };
        self.out.send(chunk).await.is_ok()
    }
    /// All of a scope's hits; at least one (possibly empty) chunk.
    pub(super) async fn whole(
        &self,
        scope: Scope,
        items: Vec<SearchHit>,
        truncated: bool,
        last: bool,
        warnings: &[SearchWarning],
    ) -> bool {
        let mut items = items.into_iter().peekable();
        loop {
            let chunk: Vec<SearchHit> = items.by_ref().take(CHUNK).collect();
            let end = items.peek().is_none();
            if !self
                .send(
                    scope,
                    chunk,
                    truncated && end,
                    last && end,
                    if end { warnings } else { &[] },
                )
                .await
            {
                return false;
            }
            if end {
                return true;
            }
        }
    }
}
