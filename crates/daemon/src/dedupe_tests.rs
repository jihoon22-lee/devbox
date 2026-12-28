use super::*;
use devbox_projects::ProjectsRemove;
use devbox_protocol::Done;
use std::sync::atomic::{AtomicUsize, Ordering};

fn ctx() -> Ctx {
    Ctx {
        channel: 1,
        streams: None,
        cancel: CancellationToken::new(),
    }
}

fn router(root: &tempfile::TempDir, count: Arc<AtomicUsize>, size: usize) -> Router<Services> {
    Router::new(super::super::build_services_for_test(root.path()))
        .register::<ProjectsRemove, _, _>(move |_, _, _| {
            let n = count.fetch_add(1, Ordering::SeqCst);
            async move {
                Ok(Done {
                    rev: format!("{n}{}", "0".repeat(size)),
                })
            }
        })
}

async fn request(dedupe: &Dedupe, router: &Router<Services>, id: usize) -> ResultValue {
    dedupe
        .dispatch(
            router,
            "projects.remove",
            ctx(),
            RawValue::from_string(r#"{"id":"one"}"#.into()).expect("params"),
            Some(id.to_string()),
            false,
        )
        .await
}

#[tokio::test(start_paused = true)]
async fn capacity_refuses_new_work_without_forgetting_the_first_request() {
    let temp = tempfile::tempdir().expect("temp");
    let count = Arc::new(AtomicUsize::new(0));
    let router = router(&temp, count.clone(), 0);
    let dedupe = Dedupe::default();
    let first = request(&dedupe, &router, 0).await.expect("first");
    tokio::time::advance(Duration::from_secs(1)).await;
    for i in 1..4096 {
        request(&dedupe, &router, i).await.expect("admitted");
    }
    let extra = request(&dedupe, &router, 4096).await;
    let repeated = request(&dedupe, &router, 0).await.expect("still retained");
    assert_eq!(repeated.get(), first.get());
    assert_eq!(extra.expect_err("capacity").error.code, "request_capacity");
    assert_eq!(count.load(Ordering::SeqCst), 4096);
    tokio::time::advance(Duration::from_secs(598)).await;
    assert_eq!(
        request(&dedupe, &router, 4096)
            .await
            .expect_err("still full")
            .error
            .code,
        "request_capacity"
    );
    tokio::time::advance(Duration::from_secs(1)).await;
    request(&dedupe, &router, 4096).await.expect("one expired");
    assert_eq!(count.load(Ordering::SeqCst), 4097);
}

#[tokio::test(start_paused = true)]
async fn idle_expiry_does_not_require_another_request() {
    let temp = tempfile::tempdir().expect("temp");
    let router = router(&temp, Arc::new(AtomicUsize::new(0)), 0);
    let dedupe = Dedupe::default();
    request(&dedupe, &router, 1).await.expect("first");
    tokio::time::advance(Duration::from_secs(599)).await;
    assert_eq!(dedupe.cache.lock().expect("entries").entries.len(), 1);
    tokio::time::advance(Duration::from_secs(1)).await;
    tokio::task::yield_now().await;
    assert!(dedupe.cache.lock().expect("entries").entries.is_empty());
}

#[tokio::test]
async fn pressure_drops_payloads_but_preserves_receipts() {
    let temp = tempfile::tempdir().expect("temp");
    let count = Arc::new(AtomicUsize::new(0));
    let router = router(&temp, count.clone(), 1024 * 1024);
    let dedupe = Dedupe::default();
    for id in 0..9 {
        let result = request(&dedupe, &router, id).await.expect("original");
        assert!(result.get().len() > 1024 * 1024);
    }
    let retry = request(&dedupe, &router, 0).await;
    assert!(matches!(retry, Err(e) if e.error.code == "result_unknown"));
    request(&dedupe, &router, 8).await.expect("recent retry");
    assert_eq!(count.load(Ordering::SeqCst), 9);
}

#[tokio::test(start_paused = true)]
async fn in_flight_entries_cannot_overflow_or_expire() {
    let cache = Arc::new(Mutex::new(Cache::default()));
    let key = |n: usize| ("search.save".to_string(), fingerprint(&n.to_string()));
    let hash = fingerprint("same");
    let pending: Vec<_> = {
        let mut book = cache.lock().expect("cache");
        (0..MAX_DEDUPE_ENTRIES)
            .map(|n| book.admit(&key(n), hash, false).expect("admitted"))
            .collect()
    };
    tokio::time::advance(Duration::from_secs(901)).await;
    {
        let mut book = cache.lock().expect("cache");
        assert!(
            matches!(book.admit(&key(4096), hash, false), Err(e) if e.error.code == "request_capacity")
        );
        let (duplicate, start) = book.admit(&key(0), hash, true).expect("pending");
        assert!(start.is_none() && duplicate.same_channel(&pending[0].0));
        assert!(
            matches!(book.admit(&key(4096), hash, true), Err(e) if e.error.code == "result_unknown")
        );
    }
    Cache::complete(&cache, key(0), 1);
    tokio::time::advance(Duration::from_secs(599)).await;
    assert!(
        cache
            .lock()
            .expect("cache")
            .admit(&key(0), hash, true)
            .is_ok()
    );
    tokio::time::advance(Duration::from_secs(1)).await;
    let mut book = cache.lock().expect("cache");
    assert!(matches!(book.admit(&key(0), hash, true), Err(e) if e.error.code == "result_unknown"));
    assert_eq!(book.entries.len(), 4095);
    assert_eq!(book.bytes, 0);
    assert!(book.admit(&key(4096), hash, false).is_ok());
}

#[tokio::test]
async fn a_single_oversize_response_reaches_the_original_caller_without_evicting_small_results() {
    let temp = tempfile::tempdir().expect("temp");
    let count = Arc::new(AtomicUsize::new(0));
    let calls = count.clone();
    let router = Router::new(crate::build_services_for_test(temp.path()))
        .register::<ProjectsRemove, _, _>(move |_, _, p| {
            calls.fetch_add(1, Ordering::SeqCst);
            async move {
                Ok(Done {
                    rev: if p.id == "huge" {
                        "0".repeat(MAX_RESULT_BYTES + 1)
                    } else {
                        "1".into()
                    },
                })
            }
        });
    let dedupe = Dedupe::default();
    let small = request(&dedupe, &router, 1).await.expect("small");
    let huge = |retry| {
        dedupe.dispatch(
            &router,
            "projects.remove",
            ctx(),
            RawValue::from_string(r#"{"id":"huge"}"#.into()).expect("params"),
            Some("2".into()),
            retry,
        )
    };
    let original = huge(false).await.expect("first large answer");
    assert!(original.get().len() > MAX_RESULT_BYTES);
    assert!(matches!(huge(true).await, Err(e) if e.error.code == "result_unknown"));
    assert!(
        matches!(request(&dedupe, &router, 2).await, Err(e) if e.error.code == "invalid_params")
    );
    assert_eq!(
        small.get(),
        request(&dedupe, &router, 1).await.expect("cached").get()
    );
    assert_eq!(count.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn an_ambiguous_handler_failure_still_keeps_a_receipt() {
    let temp = tempfile::tempdir().expect("temp");
    let count = Arc::new(AtomicUsize::new(0));
    let calls = count.clone();
    let router = Router::new(crate::build_services_for_test(temp.path()))
        .register::<ProjectsRemove, _, _>(move |_, _, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            async move { panic!("fixture after commit") }
        });
    let dedupe = Dedupe::default();
    for _ in 0..2 {
        let result = tokio::time::timeout(Duration::from_secs(5), request(&dedupe, &router, 1))
            .await
            .expect("no stranded waiter");
        assert!(matches!(result, Err(e) if e.error.code == "result_unknown"));
    }
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert_eq!(dedupe.cache.lock().expect("cache").expires.len(), 1);
}

#[tokio::test]
async fn lookups_keep_authoritative_errors_and_never_start_missing_requests() {
    let temp = tempfile::tempdir().expect("temp");
    let count = Arc::new(AtomicUsize::new(0));
    let calls = count.clone();
    let router = Router::new(crate::build_services_for_test(temp.path()))
        .register::<ProjectsRemove, _, _>(move |_, _, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            async move { Err(devbox_protocol::Fail::Internal("owned fixture".into())) }
        });
    let dedupe = Dedupe::default();
    let call = |ctx, id: Option<&str>, lookup| {
        dedupe.dispatch(
            &router,
            "projects.remove",
            ctx,
            RawValue::from_string(r#"{"id":"one"}"#.into()).expect("params"),
            id.map(str::to_owned),
            lookup,
        )
    };
    let cancelled = ctx();
    cancelled.cancel.cancel();
    assert_eq!(
        call(cancelled, Some("one"), false)
            .await
            .expect_err("cancelled")
            .error
            .code,
        "cancelled"
    );
    for id in [None, Some("one")] {
        assert_eq!(
            call(ctx(), id, true).await.expect_err("unknown").error.code,
            "result_unknown"
        );
    }
    assert_eq!(count.load(Ordering::SeqCst), 0);
    let original = call(ctx(), Some("one"), false)
        .await
        .expect_err("handler error");
    let cached = call(ctx(), Some("one"), true)
        .await
        .expect_err("cached error");
    assert_eq!(cached.error.code, "internal");
    assert!(original.diagnostic_id.is_some());
    assert_eq!(cached.diagnostic_id, original.diagnostic_id);
    assert_eq!(count.load(Ordering::SeqCst), 1);
}
