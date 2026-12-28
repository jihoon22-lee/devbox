//! The daemon publishes the resolved location before submitting the unit.
//! The wrapper binds that immutable file to every invocation, including
//! automatic restarts the daemon never observes.
use super::*;
use crate::log_observation::RunLocationContext;

impl ExitStore {
    pub(crate) fn prepare_location(&self, location: &RunLocationContext) -> Result<(), ExitError> {
        let _guard = self.lock()?;
        let previous = self.current_attempt()?;
        if previous.is_some() || self.path("location").try_exists()? {
            // Pre-upgrade attempts have no per-invocation location to compare.
            atomic_write(
                &self.path("replaced"),
                previous.as_deref().unwrap_or_default().as_bytes(),
            )?;
        }
        atomic_write(&self.path("location"), &serde_json::to_vec(location)?)
    }
    /// The old attempt remains on disk until the new wrapper calls begin().
    /// An empty marker means there was a location but no previous attempt.
    fn replaced_attempt(&self) -> Result<Option<Vec<u8>>, ExitError> {
        match fs::read(self.path("replaced")) {
            Ok(previous) => Ok(Some(previous)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
    pub(crate) fn was_replaced(&self, attempt: &str) -> Result<bool, ExitError> {
        Ok(self.replaced_attempt()?.as_deref() == Some(attempt.as_bytes()))
    }
    /// A replacement reuses the run ID. Until its wrapper starts, the old
    /// attempt and exit may still be on disk, bound to the old location file.
    pub(crate) fn current_exit(
        &self,
        current: Option<&str>,
    ) -> Result<Option<ExitRecord>, ExitError> {
        use std::os::unix::fs::MetadataExt;
        let Some(record) = self
            .read()?
            .filter(|r| Some(r.attempt_id.as_str()) == current)
        else {
            return Ok(None);
        };
        if let Some(previous) = self.replaced_attempt()? {
            if previous == record.attempt_id.as_bytes() {
                return Ok(None);
            }
            let bound = self.path(&format!("{}.location", record.attempt_id));
            if bound.try_exists()? {
                let old = fs::metadata(bound)?;
                let new = fs::metadata(self.path("location"))?;
                if (old.dev(), old.ino()) != (new.dev(), new.ino()) {
                    return Ok(None);
                }
            }
        }
        Ok(Some(record))
    }

    pub(super) fn bind_location(&self, attempt: &str) -> Result<(), ExitError> {
        let location = self.path("location");
        // Direct invocations and pre-upgrade units lack a published location.
        if !location.try_exists()? {
            return Ok(());
        }
        let saved = self.path(&format!("{attempt}.location"));
        fs::hard_link(location, saved)?;
        File::open(&self.dir)?.sync_all()?;
        Ok(())
    }
    pub(crate) fn location(
        &self,
        attempt: Option<&str>,
    ) -> Result<Option<RunLocationContext>, ExitError> {
        if let Some(attempt) = attempt {
            validate_identity(attempt)?;
            let bytes = fs::read(self.path(&format!("{attempt}.location")))?;
            return Ok(Some(serde_json::from_slice(&bytes)?));
        }
        // Old lines have no invocation. Never assign one to the current
        // folder after replacement, including restarts predating this format.
        if self.path("replaced").try_exists()? {
            return Err(ExitError::NoAttempt);
        }
        if !self.path("location").try_exists()? && self.dir.try_exists()? {
            let prefix = format!("{}.", self.run);
            for entry in fs::read_dir(&self.dir)? {
                let name = entry?.file_name();
                let name = name.to_string_lossy();
                if name.starts_with(&prefix) && name.ends_with(".retired") {
                    return Err(ExitError::NoAttempt);
                }
            }
        }
        Ok(None)
    }
}
