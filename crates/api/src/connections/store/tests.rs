use super::*;
use crate::MIGRATIONS;
use crate::connections::{
    ConnectionConfig, ExternalOperation, ExternalProtocol, ExternalSnapshot, ExternalState,
};
use devbox_core::Db;
use std::path::Path;
use uuid::Uuid;

fn opened(root: &Path) -> Db {
    Db::open(&root.join("db"), &root.join("backup"), "owned", MIGRATIONS).expect("test DB")
}
fn id() -> String {
    Uuid::new_v4().to_string()
}

#[tokio::test]
async fn claiming_is_durable_unique_and_recovery_never_requeues_work() {
    let dir = tempfile::tempdir().expect("owned");
    let db = opened(dir.path());
    let link = id();
    let nonce = id();
    let connection = AgentConnection {
        id: link.clone(),
        version: 1,
        info: None,
        checked_ms: None,
        archived: false,
        config: ConnectionConfig {
            name: "test".into(),
            protocol: ExternalProtocol::AgUi,
            endpoint: "https://test.invalid/".into(),
            card_url: None,
            secret_ref: None,
            write: true,
        },
    };
    let header = ExternalHeader {
        id: nonce.clone(),
        connection: link.clone(),
        version: 1,
        origin: None,
        previous: None,
        operation: ExternalOperation::Send,
        delivery: ExternalDelivery::Pending,
        state: ExternalState::Submitted,
        remote_id: None,
        started_ms: 1,
        updated_ms: 1,
        update: 1,
        fault: None,
    };
    let task = ExternalTask {
        header: header.clone(),
        snapshot: ExternalSnapshot {
            state: ExternalState::Submitted,
            ..Default::default()
        },
    };
    let item = task.clone();
    db.write(move |tx| {
        put_connection(tx, &connection)?;
        insert(tx, &item, "claim", None)?;
        assert!(insert(tx, &item, "again", None).is_err());
        Ok(())
    })
    .await
    .expect("insert");
    drop(db);
    let db = opened(dir.path());
    let key = nonce.clone();
    db.write(move |tx| {
        assert_eq!(
            interrupted(tx)?,
            vec![(header.connection.clone(), key.clone())]
        );
        let mut old = read_task(tx, &header.connection, &key)?.expect("original");
        assert_eq!(old, task);
        recover(&mut old);
        update(tx, &old)?;
        assert!(interrupted(tx)?.is_empty());
        Ok(())
    })
    .await
    .expect("recover");
    let row = db
        .read(move |tx| read_task(tx, &link, &nonce))
        .await
        .expect("read")
        .expect("receipt");
    assert_eq!(row.header.delivery, ExternalDelivery::Unconfirmed);
    assert_eq!(row.header.state, ExternalState::Disconnected);
    assert_eq!(row.header.update, 2);
}
