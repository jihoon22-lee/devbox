//! A personal run's command starts only while its unit stands in the saved folder. systemd
//! follows a link put in the folder's place, also when it restarts a service by itself.
use devbox_runtime::{
    FolderCheck,
    exit_record::{ExitRecord, ExitSource, ExitStore, Exited, now_ms},
    launch::{FOLDER_CHANGED_EXIT, FOLDER_EXITS, SAVED_FOLDER_ENV},
    logfile::{Stream, Writer},
};
use std::{os::unix::process::ExitStatusExt, path::Path, process::ExitStatus};

const REFUSED: &str = "저장한 폴더가 없거나 다른 곳을 가리켜 명령을 시작하지 않았습니다. \
                       [수정]에서 폴더를 다시 골라 주세요.";

/// Records the attempt as failed, with its reason in the log, when this process does not stand
/// in the folder its unit names. `None`: go on. A project's unit names none.
pub(crate) async fn refusal(run: &str, attempt: &str) -> anyhow::Result<Option<ExitStatus>> {
    let Some(saved) = std::env::var_os(SAVED_FOLDER_ENV) else {
        return Ok(None);
    };
    if let Some(saved) = saved.to_str()
        && FolderCheck::default().holds(Path::new("."), saved).await
    {
        return Ok(None);
    }
    let paths = crate::paths()?;
    let store = ExitStore::new(&paths.data_dir.join("runs"), run)?;
    let _execution = store.execution_guard()?;
    store.begin(attempt)?;
    let mut writer = Writer::open(&store.log_path())?;
    writer.begin_attempt(attempt)?;
    writer.write_line(Stream::System, REFUSED.as_bytes())?;
    let record = ExitRecord {
        attempt_id: attempt.into(),
        code: Some(FOLDER_CHANGED_EXIT),
        signal: None,
        ended_ms: now_ms(),
        by: ExitSource::Wrapper,
        service_result: None,
    };
    if store.finish(&record)? {
        let event = Exited {
            run_id: run.into(),
            attempt_id: attempt.into(),
        };
        super::notify(&paths, event).await;
    }
    Ok(Some(ExitStatus::from_raw(FOLDER_CHANGED_EXIT << 8)))
}

/// A command of a personal run that itself ends with one of the folder's codes must not end
/// the unit with it, or systemd would not restart its service. The record keeps the real code.
pub(crate) fn unit_status(status: ExitStatus) -> ExitStatus {
    if std::env::var_os(SAVED_FOLDER_ENV).is_some()
        && status.code().is_some_and(|c| FOLDER_EXITS.contains(&c))
    {
        ExitStatus::from_raw(1 << 8)
    } else {
        status
    }
}
