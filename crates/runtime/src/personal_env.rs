//! What can be shown and confirmed for a personal command without looking up secrets.
use crate::{RunDef, RuntimeError, launch::SAVED_FOLDER_ENV};

pub(crate) fn normalize(def: &mut RunDef) -> Result<(), RuntimeError> {
    let (id, env, secrets) = match def {
        RunDef::Task(d) => (&d.id, &mut d.env, &d.secrets),
        RunDef::Service(d) => (&d.id, &mut d.env, &d.secrets),
        RunDef::Schedule(_) => return Ok(()),
    };
    let invalid = |reason: &str| RuntimeError::DefInvalid {
        id: id.clone(),
        reason: reason.into(),
    };
    if env.contains_key(SAVED_FOLDER_ENV) || secrets.iter().any(|key| key == SAVED_FOLDER_ENV) {
        return Err(invalid("DEVBOX_RUN_FOLDER is reserved"));
    }
    if secrets.iter().any(|key| env.contains_key(key)) {
        return Err(invalid("conflicting environment sources"));
    }
    if let Some(value) = env.get_mut("DEVBOX_PORT") {
        let port = value
            .parse::<u16>()
            .ok()
            .filter(|v| *v > 0)
            .ok_or_else(|| invalid("DEVBOX_PORT must be 1..65535"))?;
        *value = port.to_string();
    }
    Ok(())
}
