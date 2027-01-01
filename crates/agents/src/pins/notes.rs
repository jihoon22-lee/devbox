//! The note index has its own replaceable database and vault identity.
use super::snapshot::Observation;
use devbox_core::IndexDb;
use rusqlite::{OptionalExtension, params};
use std::{collections::HashMap, sync::Arc};

#[derive(Clone)]
pub(crate) struct PinIndex {
    pub db: IndexDb,
    pub source: Arc<dyn Fn() -> Vec<u8> + Send + Sync>,
}

impl crate::AgentsService {
    pub fn use_pin_index(&self, db: IndexDb, source: impl Fn() -> Vec<u8> + Send + Sync + 'static) {
        let _ = self.pin_index.set(PinIndex {
            db,
            source: Arc::new(source),
        });
    }
    pub(super) async fn observe_notes(&self, paths: Vec<String>) -> HashMap<String, Observation> {
        let Some(index) = self.pin_index.get().filter(|_| !paths.is_empty()) else {
            return HashMap::new();
        };
        let source = index.source.clone();
        index
            .db
            .read(move |tx| {
                let current = source();
                let mut stmt = tx.prepare(
                    "SELECT title,hash FROM notes_files
                WHERE path=?1 AND EXISTS(SELECT 1 FROM notes_vault WHERE id=?2)",
                )?;
                let mut result = HashMap::new();
                for path in paths {
                    if let Some(value) = stmt
                        .query_row(params![path, current], |row| {
                            Ok(Observation::note(
                                &current,
                                &row.get::<_, String>(0)?,
                                row.get::<_, String>(1)?,
                            ))
                        })
                        .optional()?
                    {
                        result.insert(path, value);
                    }
                }
                if current != source() {
                    result.clear();
                }
                Ok(result)
            })
            .await
            .unwrap_or_default()
    }
}
