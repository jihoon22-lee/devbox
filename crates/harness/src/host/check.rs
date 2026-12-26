//! Filesystem calls can block indefinitely. Never tie the host runtime or
//! its shutdown to the thread doing the last look.
use crate::settings_hash::FolderCheck;
use std::{path::PathBuf, time::Duration};
use tokio::{
    sync::oneshot,
    time::{Instant, timeout_at},
};

const LIMIT: Duration = Duration::from_secs(10);
const UNREADABLE: &str = "맡긴 폴더의 도구 설정을 확인하지 못했습니다. 시작하지 않았습니다.";

pub(super) struct Pending {
    until: Instant,
    result: oneshot::Receiver<Result<(), String>>,
}

impl Pending {
    pub(super) fn begin(check: FolderCheck, work: PathBuf) -> Self {
        let until = Instant::now() + LIMIT;
        let (send, result) = oneshot::channel();
        let _ = std::thread::Builder::new().spawn(move || {
            #[cfg(test)]
            super::serve_tests::wait_at_check(&work);
            let _ = send.send(check.verify(&work));
        });
        Self { until, result }
    }

    pub(super) async fn finished(&mut self) -> Result<(), String> {
        match timeout_at(self.until, &mut self.result).await {
            Ok(Ok(result)) if Instant::now() < self.until => result,
            _ => Err(UNREADABLE.to_owned()),
        }
    }
}
