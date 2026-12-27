use super::{connection::Connection, deploy, paint_trace::start_phase, wsl};
use crate::core::{
    bridge::{self, Event},
    connection::{INSTANCE, IpcError},
    deploy::{SetupTrigger, startup::ReadyBridge},
    paint_trace::StartPhase,
    process::{PipedChild, ShellError},
    secrets::{self, NativeSecrets},
    settings, wsl as selection,
};
use tauri::{AppHandle, Manager, ipc::InvokeResponseBody};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct NativeQueue(std::collections::VecDeque<Vec<u8>>);
impl Drop for NativeQueue {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        for frame in &mut self.0 {
            frame.zeroize();
        }
    }
}

pub async fn run(
    app: &AppHandle,
    conn: &Connection,
    generation: u64,
    forced: Option<String>,
    trigger: SetupTrigger,
    cancel: CancellationToken,
) {
    conn.gate(app, generation, "checking", None, None);
    start_phase(StartPhase::Supervise);
    let list = match wsl::distros() {
        Ok(list) => list
            .into_iter()
            .filter(|d| !selection::is_internal(&d.name))
            .collect::<Vec<_>>(),
        Err(e) => {
            conn.gate(app, generation, "setupFailed", Some(e.to_string()), None);
            return;
        }
    };
    if list.is_empty() {
        conn.gate(app, generation, "noWsl", None, None);
        return;
    }
    let path = match app.path().app_local_data_dir() {
        Ok(p) => p.join("settings.json"),
        Err(e) => {
            conn.gate(app, generation, "setupFailed", Some(e.to_string()), None);
            return;
        }
    };
    let saved = match settings::load(&path) {
        Ok(s) => s,
        Err(e) => {
            conn.settings_invalid(app, generation, &path, &e);
            return;
        }
    };
    super::shortcuts::settings_loaded(app, saved.global_shortcuts);
    let chosen = forced.or_else(|| selection::pick(&list, saved.distro.as_deref()));
    let Some(distro) = chosen else {
        conn.gate(app, generation, "chooseDistro", None, Some(list));
        return;
    };
    if let Err(e) = selection::validate_choice(&list, &distro) {
        let state = if list.iter().any(|d| d.name == distro && d.version == 1) {
            "wsl1"
        } else {
            "chooseDistro"
        };
        conn.gate(
            app,
            generation,
            state,
            Some(if state == "wsl1" {
                distro.clone()
            } else {
                format!("{distro}: {e}")
            }),
            Some(list),
        );
        return;
    }
    if let Err(e) = selection::remember_choice(&path, saved.distro.as_deref(), &distro) {
        conn.gate(
            app,
            generation,
            "setupFailed",
            Some(format!("설정을 저장하지 못했습니다: {e}")),
            None,
        );
        return;
    }
    start_phase(StartPhase::Distro);
    let mut first_probe = true;
    let setup = crate::core::supervision::prepare_wsl(
        trigger,
        &cancel,
        || {
            deploy::launch(
                app,
                &distro,
                INSTANCE,
                trigger,
                std::mem::take(&mut first_probe),
                cancel.clone(),
                || conn.gate(app, generation, "deploying", None, None),
            )
        },
        || conn.gate(app, generation, "reconnectingWsl", None, Some(list)),
        tokio::time::sleep,
    )
    .await;
    let mut prepared = match setup {
        Ok(prepared) => prepared,
        Err(e) => {
            if !cancel.is_cancelled() {
                let (state, detail) = match e {
                    ShellError::SystemdOff => ("systemdOff", distro),
                    _ => ("setupFailed", e.to_string()),
                };
                conn.gate(app, generation, state, Some(detail), None);
            }
            return;
        }
    };
    let mut backoff = devbox_mux::Backoff::default();
    loop {
        if cancel.is_cancelled() {
            if let Some(bridge) = prepared.take() {
                bridge.discard().await;
            }
            return;
        }
        conn.gate(app, generation, "connecting", None, None);
        let (result, ready_at) = bridge_once(
            app,
            conn,
            generation,
            &distro,
            cancel.clone(),
            prepared.take(),
        )
        .await;
        if conn.state().close_generation(generation) {
            conn.broadcast(app);
        }
        if cancel.is_cancelled() {
            return;
        }
        if ready_at.is_some_and(|at| at.elapsed() >= std::time::Duration::from_secs(10)) {
            backoff.reset();
        }
        if let Err(e) = result {
            conn.gate(app, generation, "bridgeFailed", Some(e.to_string()), None);
        }
        tokio::select! {_=cancel.cancelled()=>return,_=tokio::time::sleep(backoff.next_delay())=>{}}
    }
}
async fn bridge_once(
    app: &AppHandle,
    conn: &Connection,
    generation: u64,
    distro: &str,
    cancel: CancellationToken,
    prepared: Option<ReadyBridge>,
) -> (Result<(), ShellError>, Option<std::time::Instant>) {
    // The installation lock is already released. All reconnects use the
    // ordinary bridge command and never repeat setup or a transfer.
    let process = if let Some(bridge) = prepared {
        bridge.start(&cancel).await
    } else {
        let mut c = wsl::command(distro);
        c.args([
            "--exec",
            "env",
            &format!("DEVBOX_INSTANCE={INSTANCE}"),
            "sh",
            "-c",
            &crate::core::deploy::exec_script(),
            "sh",
            "bridge",
        ]);
        PipedChild::spawn(c).await
    };
    let mut owned = match process {
        Ok(process) => process,
        Err(error) => return (Err(error), None),
    };
    let (writer, writes) = mpsc::channel(128);
    let (events, mut incoming) = mpsc::channel(16);
    let bridge_cancel = cancel.child_token();
    {
        let mut state = conn.state();
        state.cancel = bridge_cancel.clone();
    }
    let drive = bridge::drive(&mut owned.child, writes, events, bridge_cancel.clone());
    tokio::pin!(drive);
    let mut ready_at: Option<std::time::Instant> = None;
    let mut native = NativeSecrets::default();
    let protector = super::secrets::CurrentUser;
    let (windows_output, mut windows_events) =
        mpsc::channel::<devbox_protocol::windows::WindowsEvent>(16);
    let mut windows_tasks = tokio::task::JoinSet::new();
    let mut windows_waiting = false;
    let (probe_output, mut probe_events) =
        mpsc::channel::<devbox_protocol::windows::WindowsProbeReply>(1);
    let mut probe_waiting = false;
    let mut probe_active: Option<String> = None;
    let mut windows_runs = std::collections::HashMap::<(String, String), CancellationToken>::new();
    let mut native_pending = NativeQueue::default();
    let mut windows_request_id = 101_u32;
    let mut windows_ack: Option<(u32, (String, String), bool)> = None;
    loop {
        tokio::select! {
            result=&mut drive=>return (result,ready_at),
            Some(_) = windows_tasks.join_next(), if !windows_tasks.is_empty() => {}
            permit = writer.reserve(), if !native_pending.0.is_empty() => {
                match permit {
                    Ok(permit) => permit.send(native_pending.0.pop_front().expect("queued native frame")),
                    Err(_) => {bridge_cancel.cancel();}
                }
            }
            Some(reply) = probe_events.recv(), if native_pending.0.len() < 8 => {
                if probe_active.as_deref()==Some(reply.probe_id.as_str()) {
                    native_pending.0.push_back(crate::core::windows::probe_output_request(&reply));
                }
            }
            Some(event) = windows_events.recv(), if native_pending.0.len() < 8 && windows_ack.is_none() => {
                let finished = matches!(event.event, devbox_protocol::windows::WindowsOutput::Finished{..}|devbox_protocol::windows::WindowsOutput::Failed);
                let key=(event.run_id.clone(),event.attempt_id.clone());
                if !windows_runs.contains_key(&key) {continue;}
                windows_ack = Some((windows_request_id,key,finished));
                native_pending.0.push_back(crate::core::windows::output_request(windows_request_id, &event));
                windows_request_id = match windows_request_id.checked_add(1) { Some(id) => id, None => {bridge_cancel.cancel();let _=drive.await;return (Err(ShellError::Invalid("Windows 실행 채널을 다시 연결합니다".into())),ready_at);} };

            }
            event=incoming.recv()=>match event{
                Some(Event::Ready)=>{
                    let opened={let mut state=conn.state();state.active_distro=Some(distro.into());state.writer=Some(writer.clone());state.open=true;state.bump();state.enqueue_reopens()};
                    if let Err(e)=opened{bridge_cancel.cancel();let _=drive.await;return (Err(ShellError::Invalid(e.to_string())),ready_at);}
                    if let Err(error) = writer.try_send(native.start(INSTANCE)) {
                        use zeroize::Zeroize;
                        error.into_inner().zeroize();
                        native.abort();
                    }
                    ready_at = Some(std::time::Instant::now());
                    conn.gate(app,generation,"ready",None,None);conn.broadcast(app);
                    start_phase(StartPhase::Bridge);
                }
                Some(Event::Frame(mut frame))=>{
                    if secrets::is_native(&frame) {
                        use zeroize::Zeroize;
                        if let Some(request)=crate::core::windows::receive_probe(&frame) {
                            probe_waiting=false;
                            if probe_active.is_some() {frame.zeroize();bridge_cancel.cancel();continue;}
                            probe_active=Some(request.probe_id.clone());
                            windows_tasks.spawn(super::windows::run_probe(request,probe_output.clone(),bridge_cancel.child_token()));
                            frame.zeroize();continue;
                        }
                        if let Some(request) = crate::core::windows::receive(&frame) {
                            windows_waiting = false;
                            let key = (request.run_id.clone(), request.attempt_id.clone());
                            if windows_runs.len() >= 4 || windows_runs.contains_key(&key) {frame.zeroize();bridge_cancel.cancel();continue;}
                            let token=bridge_cancel.child_token();
                            let tracking = {
                                let lifecycle = app.state::<super::quit::QuitState>();
                                let quit = lifecycle.state.lock().expect("quit state");
                                app.state::<super::native_activity::Activity>().reserve(&request, quit.sealed())
                            };
                            windows_runs.insert(key, token.clone());
                            if let Some(tracking) = tracking {
                                let mut tracking = Some(tracking);
                                windows_tasks.spawn(super::windows::run_windows_tracked(
                                    request,
                                    windows_output.clone(),
                                    token,
                                    move |event| match event {
                                        super::windows::SpawnNotice::NotSpawned => {
                                            if let Some(t) = tracking.take() {
                                                t.not_spawned();
                                            }
                                            true
                                        }
                                        super::windows::SpawnNotice::Spawned(child) => {
                                            let captured =
                                                tracking.as_mut().is_some_and(|t| t.spawned(child));
                                            if captured {
                                                tracking = None;
                                            }
                                            captured
                                        }
                                        super::windows::SpawnNotice::AbortedBeforeStart { exited } => {
                                            if let Some(t) = tracking.take() {
                                                t.abort_unstarted(exited);
                                            }
                                            false
                                        }
                                    },
                                ));
                            } else {
                                let output=windows_output.clone();
                                let identity=devbox_protocol::windows::RunIdentity { run_id:request.run_id.clone(),attempt_id:request.attempt_id.clone() };
                                drop(request);
                                windows_tasks.spawn(async move {
                                    let _=output.send(devbox_protocol::windows::WindowsEvent {
                                        run_id:identity.run_id,attempt_id:identity.attempt_id,event:devbox_protocol::windows::WindowsOutput::Failed,
                                    }).await;
                                });
                            }
                            if windows_runs.len() < 4 {
                                native_pending.0.push_back(crate::core::windows::next_request());
                                windows_waiting = true;
                            }
                            frame.zeroize();
                            continue;
                        }
                        #[derive(serde::Deserialize)]
                        struct Meta<'a> {
                            #[serde(rename="type")] kind: &'a str,
                            id: Option<u32>,
                            #[serde(borrow)] error: Option<&'a serde_json::value::RawValue>,
                        }
                        let meta = serde_json::from_slice::<Meta>(&frame[devbox_protocol::frame::HEADER_LEN..]).ok();
                        let welcome = meta.as_ref().is_some_and(|m| m.kind == "welcome");
                        if let Some(meta)=&meta && meta.kind=="response" && meta.id==Some(crate::core::windows::PROBE_OUTPUT_ID) && probe_active.is_some() {
                            probe_active=None;
                            if !probe_waiting {native_pending.0.push_back(crate::core::windows::probe_next_request());probe_waiting=true;}
                        }
                        if let Some(meta) = &meta && meta.kind == "response" && meta.id == windows_ack.as_ref().map(|a|a.0) && windows_ack.is_some() {
                            let (_,key,finished)=windows_ack.take().expect("pending output ACK");
                            if finished || meta.error.is_some() {
                                crate::core::windows::finish_run(&mut windows_runs,&key);
                                if !windows_waiting {native_pending.0.push_back(crate::core::windows::next_request());windows_waiting=true;}
                            }
                        }

                        if let Some(outgoing) = native.receive(&frame, &protector) { native_pending.0.push_back(outgoing); }
                        if welcome && !probe_waiting {
                            native_pending.0.push_back(crate::core::windows::probe_next_request());probe_waiting=true;
                        }
                        if welcome && !windows_waiting {
                            native_pending.0.push_back(crate::core::windows::next_request());
                            windows_waiting = true;
                        }
                        frame.zeroize();
                        continue;
                    }
                    // Only clone routing metadata while locked; IPC never runs inside the mutex.
                    let target = {
                        let state = conn.state();
                        state.mux.inbound(&frame).and_then(|label| {
                            state.channels.get(label).map(|lease| {
                                (label.clone(), lease.id.clone(), lease.channel.clone())
                            })
                        })
                    };
                    if let Some((label, lease_id, channel)) = target
                        && let Err(e) = channel.send(InvokeResponseBody::Raw(frame))
                    {
                        if label == "main" {
                            bridge_cancel.cancel();
                            let _ = drive.await;
                            return (Err(ShellError::Invalid(e.to_string())), ready_at);
                        }
                        if conn.state().detach(&label, Some(&lease_id)) {
                            conn.broadcast(app);
                        }
                    }
                }
                None=>{bridge_cancel.cancel();let result=drive.await;return (result,ready_at);}
            }
        }
    }
}
fn log_tail_command(distro: &str, lines: u16) -> tokio::process::Command {
    let mut command = wsl::command(distro);
    command.args(crate::core::log_tail::args(INSTANCE, lines));
    command
}
/// [자세히] on the connection screen. The gate is not ready then, so this reads the distro
/// the supervisor saved before its systemd, deploy and bridge steps.
#[tauri::command]
pub async fn daemon_log_tail(
    app: AppHandle,
    window: tauri::WebviewWindow,
    conn: tauri::State<'_, Connection>,
    lines: u16,
) -> Result<String, IpcError> {
    super::preferences::main_only(&window)?;
    let path = super::preferences::settings_path(&app)?;
    let saved = settings::load(&path)
        .map_err(|error| IpcError::new(settings::unreadable(&path, &error)))?;
    let distro = saved
        .distro
        .ok_or_else(|| IpcError::new("로그를 읽을 WSL 배포판을 아직 정하지 않았습니다"))?;
    let output = crate::core::process::run_tail(
        log_tail_command(&distro, lines),
        std::time::Duration::from_secs(15),
        conn.operation_cancel(),
        crate::core::log_tail::MAX_BYTES,
    )
    .await
    // A failed run may carry journalctl output too; both results stay within the same bound.
    .map_err(|error| IpcError::new(crate::core::log_tail::cap(&error.to_string())))?;
    let text = crate::core::wsl::decode_output(&output.stdout);
    Ok(crate::core::log_tail::cap(&text).to_owned())
}
#[cfg(test)]
mod tests {
    use crate::core::{channel::CHANNEL, connection::INSTANCE};
    #[test]
    fn log_tail_runs_journalctl_in_the_chosen_distro_without_a_shell() {
        let command = super::log_tail_command("Ubuntu", u16::MAX);
        let command = command.as_std();
        assert_eq!(command.get_program(), devbox_win::sysbin::wsl_exe());
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let unit = format!("{}@{INSTANCE}.service", CHANNEL.config().daemon_unit);
        assert_eq!(
            args,
            [
                "-d",
                "Ubuntu",
                "--exec",
                "journalctl",
                "--user",
                "-u",
                &unit,
                "-n",
                "200",
                "--no-pager",
                "-o",
                "cat"
            ]
        );
    }
}
