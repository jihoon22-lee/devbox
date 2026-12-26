use super::*;
use crate::model::place::Machine;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[tokio::test]
async fn a_batch_reads_the_machine_once_and_keeps_stored_sessions() -> T {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let a = fixture_with_machine(
        "",
        Some(Arc::new(move || {
            let known = count.fetch_add(1, Ordering::SeqCst) > 0;
            Box::pin(async move {
                Machine {
                    host: known.then(|| "workbox".into()),
                    home: Some("/home/operator".into()),
                    distro: None,
                }
            })
        })),
    );
    a.projects.lock().expect("projects").push(
        ProjectMatch::folder("x".into(), "/home/operator/work/x".into(), None, vec![])
            .expect("fixture"),
    );
    for start in [1000, 5000] {
        a.send(vec![
            a.fg("shell", "operator@workbox:~/work/x", start, start),
            a.fg(
                "shell",
                "operator@workbox:/home/operator/work/x",
                start + 1000,
                start + 1000,
            ),
            a.pause(start + 2000),
        ])
        .await
        .map_err(fail)?;
        a.flush().await;
    }
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let rows = a.sessions().await;
    assert_eq!(
        rows.iter()
            .map(|r| r.project_id.as_deref())
            .collect::<Vec<_>>(),
        [None, None, Some("x"), Some("x")]
    );
    assert!(rows[0].title == rows[2].title);
    Ok(())
}
