use super::state::Services;
use devbox_protocol::{CommonError, Ctx, DispatchError, MethodKind, Router};
use futures::FutureExt;
use serde_json::value::RawValue;
use std::collections::{HashMap, VecDeque};
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

const MAX_DEDUPE_ENTRIES: usize = 4096;
const MAX_RESULT_BYTES: usize = 8 * 1024 * 1024;
const RECEIPT_TTL: Duration = Duration::from_secs(600);

fn fingerprint(text: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes()).into()
}

type ResultValue = Result<Box<RawValue>, DispatchError>;
type Receiver = watch::Receiver<Option<ResultValue>>;
type Sender = watch::Sender<Option<ResultValue>>;
type Key = (String, [u8; 32]);

struct Entry {
    params: [u8; 32],
    // All current waiters own a receiver too. Dropping this copy only affects later lookups.
    result: Option<Receiver>,
}

#[derive(Default)]
struct Cache {
    entries: HashMap<Key, Entry>,
    // Both queues are in completion order. In-flight calls have no expiry.
    expires: VecDeque<(Instant, Key)>,
    results: VecDeque<(Key, usize)>,
    bytes: usize,
    timer: Option<tokio::task::AbortHandle>,
}

impl Drop for Cache {
    fn drop(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.abort();
        }
    }
}

fn result_bytes(result: &ResultValue) -> usize {
    match result {
        Ok(raw) => raw.get().len(),
        Err(e) => {
            e.error.code.len()
                + e.error.detail.as_ref().map_or(0, |d| d.get().len())
                + e.diagnostic_id.as_ref().map_or(0, String::len)
        }
    }
}

fn unknown() -> DispatchError {
    DispatchError::common(CommonError::ResultUnknown)
}

impl Cache {
    fn forget_oldest_result(&mut self) {
        let (key, size) = self.results.pop_front().expect("cached result");
        self.entries.get_mut(&key).expect("receipt").result = None;
        self.bytes -= size;
    }

    fn expire(&mut self, now: Instant) {
        while self.expires.front().is_some_and(|(at, _)| *at <= now) {
            let (_, key) = self.expires.pop_front().expect("expired");
            if self.results.front().is_some_and(|(k, _)| *k == key) {
                self.forget_oldest_result();
            }
            self.entries.remove(&key);
        }
    }

    fn admit(
        &mut self,
        key: &Key,
        params: [u8; 32],
        retry_only: bool,
    ) -> Result<(Receiver, Option<Sender>), DispatchError> {
        self.expire(Instant::now());
        if let Some(entry) = self.entries.get(key) {
            if entry.params != params {
                return Err(DispatchError::common(CommonError::InvalidParams {
                    reason: "clientRequestId was already used with different params".into(),
                }));
            }
            return Ok((entry.result.clone().ok_or_else(unknown)?, None));
        }
        if retry_only {
            return Err(unknown());
        }
        if self.entries.len() >= MAX_DEDUPE_ENTRIES {
            return Err(DispatchError::common(CommonError::RequestCapacity));
        }
        let (send, receive) = watch::channel(None);
        self.entries.insert(
            key.clone(),
            Entry {
                params,
                result: Some(receive.clone()),
            },
        );
        Ok((receive, Some(send)))
    }

    fn complete(owner: &Arc<Mutex<Self>>, key: Key, bytes: usize) {
        let mut cache = owner.lock().expect("dedupe");
        let now = Instant::now();
        cache.expire(now);
        let until = now + RECEIPT_TTL;
        cache.expires.push_back((until, key.clone()));
        if bytes > MAX_RESULT_BYTES {
            cache.entries.get_mut(&key).expect("receipt").result = None;
        } else {
            while cache.bytes + bytes > MAX_RESULT_BYTES {
                cache.forget_oldest_result();
            }
            cache.results.push_back((key, bytes));
            cache.bytes += bytes;
        }
        if cache.timer.is_some() {
            return;
        }
        // One timer for the oldest completion. It cannot retain results or delay shutdown.
        let weak = Arc::downgrade(owner);
        let timer = tokio::spawn(async move {
            let mut next = until;
            loop {
                tokio::time::sleep_until(next).await;
                let Some(owner) = weak.upgrade() else { break };
                let mut cache = owner.lock().expect("dedupe");
                cache.expire(Instant::now());
                let Some((at, _)) = cache.expires.front() else {
                    cache.timer = None;
                    break;
                };
                next = *at;
            }
        });
        cache.timer = Some(timer.abort_handle());
    }
}

#[derive(Default)]
pub(super) struct Dedupe {
    cache: Arc<Mutex<Cache>>,
    pub tracker: tokio_util::task::TaskTracker,
}

impl Dedupe {
    pub async fn dispatch(
        &self,
        router: &Router<Services>,
        method: &str,
        ctx: Ctx,
        params: Box<RawValue>,
        crid: Option<String>,
        retry_only: bool,
    ) -> ResultValue {
        if router.kind_of(method) != Some(MethodKind::Mutation) {
            if retry_only {
                return Err(unknown());
            }
            return router.dispatch(method, ctx, params).await;
        }
        if ctx.cancel.is_cancelled() {
            return Err(DispatchError::common(CommonError::Cancelled));
        }
        let key = crid.map(|id| (method.to_owned(), fingerprint(&id)));
        let (mut receiver, execute) = if let Some(key) = &key {
            // Hash outside the shared lock, even for a large request.
            let hash = fingerprint(params.get());
            self.cache
                .lock()
                .expect("dedupe")
                .admit(key, hash, retry_only)?
        } else if retry_only {
            return Err(unknown());
        } else {
            let (send, receive) = watch::channel(None);
            (receive, Some(send))
        };
        if let Some(send) = execute {
            // An accepted mutation owns its execution. Cancelling a waiter must not
            // discard a DB job's eventual committed result or permit a retry effect.
            let execution = router.dispatch(
                method,
                Ctx {
                    channel: ctx.channel,
                    streams: ctx.streams.clone(),
                    cancel: CancellationToken::new(),
                },
                params,
            );
            let cache = self.cache.clone();
            self.tracker.spawn(async move {
                let result = if let Some(key) = key {
                    // A panicked handler may have committed. Keep its receipt and unblock waiters.
                    let result = AssertUnwindSafe(execution)
                        .catch_unwind()
                        .await
                        .unwrap_or_else(|_| Err(unknown()));
                    Cache::complete(&cache, key, result_bytes(&result));
                    result
                } else {
                    execution.await
                };
                send.send_replace(Some(result));
            });
        } else {
            // The fingerprint is sufficient while we wait for an in-flight call.
            drop(params);
        }
        loop {
            if let Some(result) = receiver.borrow_and_update().clone() {
                return result;
            }
            tokio::select! {
                _ = ctx.cancel.cancelled() => return Err(DispatchError::common(CommonError::Cancelled)),
                changed = receiver.changed() => if changed.is_err() {
                    return Err(DispatchError::internal(method, "dedupe execution dropped"));
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use devbox_projects::ProjectsRemove;
    use devbox_protocol::Done;
    use std::future::{Future, poll_fn};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn fingerprints_preserve_retry_identity_without_retaining_plaintext() {
        let temp = tempfile::tempdir().expect("owned fixture");
        let services = super::super::build_services_for_test(temp.path());
        let count = Arc::new(AtomicUsize::new(0));
        let set_count = count.clone();
        let delete_count = count.clone();
        let router = Router::new(services)
            .register::<devbox_secrets::Set, _, _>(move |_, _, _| {
                set_count.fetch_add(1, Ordering::SeqCst);
                async { Ok(Done { rev: "1".into() }) }
            })
            .register::<devbox_secrets::Delete, _, _>(move |_, _, _| {
                delete_count.fetch_add(1, Ordering::SeqCst);
                async { Ok(Done { rev: "2".into() }) }
            });
        let dedupe = Dedupe::default();
        let ctx = || Ctx {
            channel: 1,
            streams: None,
            cancel: CancellationToken::new(),
        };
        let raw = || {
            serde_json::value::to_raw_value(&devbox_secrets::SetSecret {
                name: "TOKEN".into(),
                value: "owned-private-value".into(),
            })
            .expect("params")
        };
        for _ in 0..2 {
            dedupe
                .dispatch(
                    &router,
                    "secrets.set",
                    ctx(),
                    raw(),
                    Some("same".into()),
                    false,
                )
                .await
                .expect("same mutation");
        }
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert_eq!(
            dedupe.cache.lock().expect("entries").entries
                [&("secrets.set".into(), fingerprint("same"))]
                .params,
            fingerprint(raw().get())
        );
        let different = serde_json::value::to_raw_value(&devbox_secrets::SetSecret {
            name: "TOKEN".into(),
            value: "different-private-value".into(),
        })
        .expect("params");
        assert_eq!(
            dedupe
                .dispatch(
                    &router,
                    "secrets.set",
                    ctx(),
                    different,
                    Some("same".into()),
                    false
                )
                .await
                .expect_err("different params")
                .error
                .code,
            "invalid_params"
        );
        dedupe
            .dispatch(
                &router,
                "secrets.delete",
                ctx(),
                serde_json::value::to_raw_value(&devbox_secrets::Name {
                    name: "TOKEN".into(),
                })
                .expect("delete"),
                Some("same".into()),
                false,
            )
            .await
            .expect("different method identity");
        assert_eq!(count.load(Ordering::SeqCst), 2);
        let bad = RawValue::from_string(r#"{"name":"TOKEN","value":123456789}"#.into())
            .expect("bad input");
        let error = router
            .dispatch("secrets.set", ctx(), bad)
            .await
            .expect_err("invalid private input");
        assert!(
            !serde_json::to_string(&error.error)
                .expect("error wire")
                .contains("123456789")
        );
        dedupe.tracker.close();
        dedupe.tracker.wait().await;
    }
    #[tokio::test]
    async fn inflight_retry_coalesces_and_cancelled_waiter_retains_committed_result() {
        let temp = tempfile::tempdir().expect("create fixture directory");
        let service = super::super::build_services_for_test(temp.path());
        let started = Arc::new(tokio::sync::Notify::new());
        let finish = Arc::new(tokio::sync::Notify::new());
        let count = Arc::new(AtomicUsize::new(0));
        let router = Arc::new(Router::new(service).register::<ProjectsRemove, _, _>({
            let (started, finish, count) = (started.clone(), finish.clone(), count.clone());
            move |_, _, _| {
                let (started, finish, count) = (started.clone(), finish.clone(), count.clone());
                async move {
                    count.fetch_add(1, Ordering::SeqCst);
                    started.notify_one();
                    finish.notified().await;
                    Ok(Done { rev: "1".into() })
                }
            }
        }));
        let dedupe = Arc::new(Dedupe::default());
        let raw = || RawValue::from_string("{\"id\":\"one\"}".into()).expect("encode fixture JSON");
        let cancel = CancellationToken::new();
        let first = tokio::spawn({
            let (dedupe, router, cancel) = (dedupe.clone(), router.clone(), cancel.clone());
            async move {
                dedupe
                    .dispatch(
                        &router,
                        "projects.remove",
                        Ctx {
                            channel: 1,
                            cancel,
                            streams: None,
                        },
                        raw(),
                        Some("same".into()),
                        false,
                    )
                    .await
            }
        });
        tokio::time::timeout(Duration::from_secs(5), started.notified())
            .await
            .expect("fixture completes before deadline");
        let mut second = std::pin::pin!(dedupe.dispatch(
            &router,
            "projects.remove",
            Ctx {
                channel: 2,
                streams: None,
                cancel: CancellationToken::new()
            },
            raw(),
            Some("same".into()),
            true,
        ));
        poll_fn(|cx| {
            assert!(
                second.as_mut().poll(cx).is_pending(),
                "retry waits on the first mutation"
            );
            std::task::Poll::Ready(())
        })
        .await;
        cancel.cancel();
        assert_eq!(
            first
                .await
                .expect("join cancelled fixture request")
                .expect_err("fixture operation must fail")
                .error
                .code,
            "cancelled"
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);
        finish.notify_one();
        let result = tokio::time::timeout(Duration::from_secs(5), second)
            .await
            .expect("fixture completes before deadline")
            .expect("fixture completes before deadline");
        let retry = dedupe
            .dispatch(
                &router,
                "projects.remove",
                Ctx {
                    channel: 3,
                    streams: None,
                    cancel: CancellationToken::new(),
                },
                raw(),
                Some("same".into()),
                false,
            )
            .await
            .expect("dispatch fixture request");
        assert_eq!(result.get(), retry.get());
        assert_eq!(count.load(Ordering::SeqCst), 1);
        dedupe.tracker.close();
        dedupe.tracker.wait().await;
    }
}

#[cfg(test)]
#[path = "dedupe_tests.rs"]
mod limits;
