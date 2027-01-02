//! A small navigation page. No transcript, hidden reasoning, arguments, form values or tool output.
use super::*;
use crate::chat::model::StoredItem;
use devbox_harness::model::ChatItemBody;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetOutline {
    pub id: String,
    pub before: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum AnchorKind {
    User,
    Answer,
    Plan,
    Files,
    Request,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OutlineAnchor {
    pub position: u64,
    pub kind: AnchorKind,
    pub label: String,
    pub at_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Outline {
    pub rows: Vec<OutlineAnchor>,
    pub before: Option<u64>,
}

const PAGE: usize = 48;
const PAGE_SQL: &str =
    "SELECT position,kind,CASE WHEN length(CAST(body AS BLOB))<=65536 AND (kind!='answer' OR open=0) THEN body END
  FROM agents_items INDEXED BY agents_items_outline WHERE chat=?1 AND position<?2
  AND kind IN ('user','answer','plan','files','request') ORDER BY position DESC LIMIT 49";

// Raw text is held only while the bounded page is masked and never serialized.
struct RawAnchor {
    position: u64,
    kind: AnchorKind,
    label: String,
    at_ms: Option<i64>,
}
fn anchor(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawAnchor> {
    let position = row.get(0)?;
    let kind = match row.get::<_, String>(1)?.as_str() {
        "user" => AnchorKind::User,
        "answer" => AnchorKind::Answer,
        "plan" => AnchorKind::Plan,
        "files" => AnchorKind::Files,
        "request" => AnchorKind::Request,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    let item = row
        .get_ref(2)
        .ok()
        .and_then(|v| v.as_str().ok())
        .and_then(|body| serde_json::from_str::<StoredItem>(body).ok());
    let label = match item.as_ref().map(|v| &v.item) {
        Some(ChatItemBody::User { text, .. }) if kind == AnchorKind::User => text.as_str(),
        Some(ChatItemBody::Answer { text, .. }) if kind == AnchorKind::Answer => text.as_str(),
        Some(ChatItemBody::Plan { text, .. }) if kind == AnchorKind::Plan => text.as_str(),
        Some(ChatItemBody::Files { files, .. }) if kind == AnchorKind::Files => {
            files.first().map_or("", |file| file.path.as_str())
        }
        _ => "",
    };
    Ok(RawAnchor {
        position,
        kind,
        label: label.to_owned(),
        at_ms: item.map(|i| i.at_ms).filter(|&n| n > 0),
    })
}

impl AgentsService {
    pub async fn outline(
        &self,
        request: GetOutline,
        mask: impl Fn(&str) -> String + Send + 'static,
    ) -> Result<Outline> {
        let before = request.before.unwrap_or(i64::MAX as u64);
        if before == 0 || before > i64::MAX as u64 {
            return Err(AgentsError::InvalidInput.into());
        }
        let (rows, before) = self
            .db
            .read(move |tx| {
                let _guard = devbox_core::log::place_only();
                if !tx
                    .prepare_cached("SELECT 1 FROM agents_chats WHERE id=?1")?
                    .exists([&request.id])?
                {
                    let exists = tx
                        .prepare_cached("SELECT 1 FROM agents_tasks WHERE id=?1")?
                        .exists([&request.id])?;
                    return Ok(Err(if exists {
                        AgentsError::NotChat {}
                    } else {
                        AgentsError::NotFound { id: request.id }
                    }));
                }
                let mut query = tx.prepare_cached(PAGE_SQL)?;
                let mut rows = query
                    .query_map(params![request.id, before], anchor)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let before = (rows.len() > PAGE).then(|| rows[PAGE - 1].position);
                rows.truncate(PAGE);
                Ok(Ok((rows, before)))
            })
            .await
            .internal("read conversation outline")?
            .map_err(Fail::Domain)?;
        tokio::task::spawn_blocking(move || {
            let rows = rows
                .into_iter()
                .map(|row| {
                    let result = mask(&row.label);
                    let label = result
                        .trim_start()
                        .chars()
                        .take(96)
                        .map(|c| if c.is_control() { ' ' } else { c })
                        .collect();
                    OutlineAnchor {
                        label,
                        kind: row.kind,
                        position: row.position,
                        at_ms: row.at_ms,
                    }
                })
                .collect();
            Outline { rows, before }
        })
        .await
        .internal("mask conversation outline")
    }
}
