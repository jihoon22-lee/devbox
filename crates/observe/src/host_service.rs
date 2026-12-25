use crate::*;
use devbox_protocol::Internal;
use std::path::PathBuf;
impl ObserveService {
    pub fn with_proc(mut self, proc: ProcFs) -> Self {
        self.proc = proc;
        self
    }
    /// The `systemctl` that `units` queries. Tests point it at a fake.
    pub fn with_systemctl(mut self, systemctl: PathBuf) -> Self {
        self.systemctl = systemctl;
        self
    }
    /// The user's own services and timers. `unit_dir` is the user's systemd unit directory.
    pub async fn units(&self, projects: Vec<ProjectRoot>, unit_dir: PathBuf) -> R<UnitsResult> {
        // The slot of the sibling host queries: polling clients cannot pile up children.
        let _permit = self
            .host_slots
            .clone()
            .acquire_owned()
            .await
            .internal("acquire host query")?;
        // A list should not stall the Runs screen.
        let timeout = std::time::Duration::from_secs(3);
        crate::units::snapshot(&self.systemctl, timeout, &unit_dir, &projects).await
    }
    /// The host listeners only. Containers are merged in by the caller, so that a slow Docker
    /// never holds a host query slot.
    pub async fn ports(&self, projects: Vec<ProjectRoot>, runs: Vec<UnitRun>) -> R<Vec<PortInfo>> {
        let permit = self
            .host_slots
            .clone()
            .acquire_owned()
            .await
            .internal("acquire host query")?;
        let proc = self.proc.clone();
        let work = tokio::task::spawn_blocking(move || {
            (
                crate::ports::ports_snapshot(&proc, &projects, &runs),
                permit,
            )
        });
        let (rows, _permit) = work.await.internal("read host ports")?;
        rows
    }
    pub async fn processes(
        &self,
        p: ProcessesQuery,
        projects: Vec<ProjectRoot>,
        runs: Vec<UnitRun>,
    ) -> R<Vec<ProcessInfo>> {
        let permit = self
            .host_slots
            .clone()
            .acquire_owned()
            .await
            .internal("acquire host query")?;
        let proc = self.proc.clone();
        let sampler = self.process_sampler.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            sampler
                .lock()
                .map_err(|_| devbox_protocol::Fail::Internal("process sampler poisoned".into()))?
                .sample(&proc, &projects, &runs, p.project_id.as_deref())
        })
        .await
        .internal("read processes")?
    }
    pub async fn kill(&self, p: KillProcess) -> R<KillResult> {
        let pid = p.pid;
        let permit = self
            .host_slots
            .clone()
            .acquire_owned()
            .await
            .internal("acquire host mutation")?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            crate::processes::kill_process(p)
        })
        .await
        .internal("signal process")??;
        Ok(KillResult { pid })
    }
    pub async fn system(&self, home: PathBuf) -> R<SystemInfo> {
        let permit = self
            .host_slots
            .clone()
            .acquire_owned()
            .await
            .internal("acquire host query")?;
        let proc = self.proc.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            crate::system::system_snapshot(&proc, &home)
        })
        .await
        .internal("read system resources")?
    }
}
