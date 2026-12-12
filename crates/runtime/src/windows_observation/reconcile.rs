use super::*;

/// The systemd wrapper can finish before it reaches windows.prepare. Only a
/// completed invocation newer than the one present at reservation is proof.
pub(super) fn fresh_exit(execution: &crate::ExecutionConfig, reader: &store::Reader) -> bool {
    let Ok(store) =
        crate::exit_record::ExitStore::new(&execution.paths.data_dir.join("runs"), &reader.run_id)
    else {
        return false;
    };
    let Ok(Some(exit)) = store.read() else {
        return false;
    };
    reader.previous_attempt.as_ref() != Some(&exit.attempt_id)
        && store
            .current_attempt()
            .is_ok_and(|id| id == Some(exit.attempt_id))
}

impl RuntimeService {
    pub(crate) async fn reconcile_windows_copies(&self) -> R<()> {
        self.reconcile_windows_selection(None).await
    }
    pub(crate) async fn reconcile_windows_target(&self, key: &str) -> R<()> {
        self.reconcile_windows_selection(Some(key)).await
    }
    async fn reconcile_windows_selection(&self, key: Option<&str>) -> R<()> {
        if self.execution.is_none() {
            return Ok(());
        }
        let execution = self.execution()?;
        let wanted = key.map(str::to_owned);
        let readers = self
            .db
            .read(move |tx| store::unresolved_for(tx, wanted.as_deref()))
            .await
            .internal("read unresolved Windows consumers")?;
        for reader in readers {
            let key = reader.copy.key.clone();
            let owned = self
                .db
                .read(move |tx| store::copy(tx, &key))
                .await
                .internal("read Windows namespace owner")?;
            if owned
                .as_ref()
                .is_none_or(|copy| copy.identity.owner != execution.windows_owner)
            {
                // A copied/moved database must not revoke a different instance/distro's grant.
                continue;
            }
            if reader.state == ReaderState::Reserved {
                // A live publisher owns its guard until actual worker exit; no age-based unlock.
                if owner_alive(&reader.owner) == Some(false) {
                    let launch = reader.copy.launch_id.clone();
                    self.db
                        .write(move |tx| store::cancel_reserved(tx, &launch))
                        .await
                        .internal("recover abandoned copy writer")?;
                }
                continue;
            }
            let launch = reader.copy.launch_id.clone();
            let key = reader.copy.key.clone();
            let (copy, attempts, observed) = self
                .db
                .read(move |tx| {
                    let observed = store::reader(tx, &launch)?;
                    Ok((
                        store::copy(tx, &key)?,
                        store::attempts(tx, &launch)?,
                        observed,
                    ))
                })
                .await
                .internal("read Windows consumer proofs")?;
            let (Some(copy), Some(reader)) = (copy, observed) else {
                continue;
            };
            for attempt in &attempts {
                match attempt.phase {
                    AttemptPhase::Intent | AttemptPhase::Assigned
                        if owner_alive(&attempt.owner) == Some(false) =>
                    {
                        if self.revoke_attempt(&copy, attempt).await.is_err() {
                            tracing::warn!("Windows pre-command revocation marker unavailable");
                        }
                    }
                    AttemptPhase::Revoked => {
                        if self.revoke_attempt(&copy, attempt).await.is_err() {
                            tracing::warn!("Windows closed grant marker unavailable");
                        }
                    }
                    AttemptPhase::Committed => {
                        let Some(assigned) = attempt.assigned.as_ref() else {
                            continue;
                        };
                        let run = RunIdentity {
                            run_id: attempt.run_id.clone(),
                            attempt_id: attempt.attempt_id.clone(),
                        };
                        let ended = match attempt.control.observes(&run, assigned) {
                            // The name vanishes with the last handle even while orphaned
                            // descendants run (I1): the holder and its receipt decide.
                            // Held once its run ended (sealed or replaced), the job not yet
                            // empty (M-3).
                            Some(ControlShape::Holder) => {
                                let (cadence, control) = (&self.probe_cadence, &attempt.control);
                                let attempt_run = AttemptRun::of(
                                    reader.state,
                                    reader.newest_nonce.as_deref(),
                                    &control.nonce,
                                );
                                holder_attempt_ended(
                                    execution,
                                    cadence,
                                    attempt_run,
                                    &copy,
                                    control,
                                    assigned,
                                )
                                .await
                            }
                            // rc.1 rule for an rc.1 row: no holder ever ran for it.
                            Some(ControlShape::Legacy) => matches!(
                                (execution.windows_observation)(assigned.clone()).await,
                                ObservationState::Empty | ObservationState::NotFound
                            ),
                            None => continue,
                        };
                        if ended {
                            let nonce = attempt.control.nonce.clone();
                            self.probe_cadence.forget(&nonce);
                            let assigned = assigned.clone();
                            self.db
                                .write_checked(move |tx| {
                                    store::observed_closed(tx, &nonce, &assigned)
                                })
                                .await
                                .internal("confirm Windows consumer exit")??;
                        }
                    }
                    _ => (),
                }
            }
            if reader.state == ReaderState::Submitted {
                let Ok(unit) = devbox_core::systemd::Systemd.show(&reader.unit).await else {
                    continue;
                };
                let has_proof = !attempts.is_empty()
                    || (unit.load_state == "not-found" && fresh_exit(execution, &reader));
                if launch_sealed(reader.state, &unit, has_proof) {
                    self.db
                        .write(move |tx| store::seal_observed(tx, &reader))
                        .await
                        .internal("seal observed Windows copy consumer")?;
                }
            }
        }
        Ok(())
    }
}
