use super::{DocumentAccess, LspError, Value};

/// Drops `relatedInformation` entries outside the project. Returns `false` when the
/// diagnostics' own document is outside, so the whole notification is dropped.
pub(super) async fn diagnostics_inside(
    value: &mut Value,
    access: &DocumentAccess,
    cache: &mut crate::uri::AccessCache,
) -> Result<bool, LspError> {
    let Some(uri) = value.pointer("/params/uri").and_then(Value::as_str) else {
        return Ok(true);
    };
    match crate::uri::resolve_cached(uri, access, cache).await {
        Ok(_) => {}
        Err(LspError::OutsideProject) => return Ok(false),
        Err(error) => return Err(error),
    }
    let Some(diagnostics) = value
        .pointer_mut("/params/diagnostics")
        .and_then(Value::as_array_mut)
    else {
        return Ok(true);
    };
    for diagnostic in diagnostics {
        let Some(related) = diagnostic
            .get_mut("relatedInformation")
            .and_then(Value::as_array_mut)
        else {
            continue;
        };
        let mut kept = Vec::with_capacity(related.len());
        for entry in related.drain(..) {
            let inside = match entry.pointer("/location/uri").and_then(Value::as_str) {
                Some(uri) => match crate::uri::resolve_cached(uri, access, cache).await {
                    Ok(_) => true,
                    Err(LspError::OutsideProject) => false,
                    Err(error) => return Err(error),
                },
                None => true,
            };
            if inside {
                kept.push(entry);
            }
        }
        *related = kept;
    }
    Ok(true)
}
/// Removes diagnostics that fail authority with `OutsideProject`, keeping the others in order.
pub(super) async fn drop_outside_diagnostics(
    value: &mut Value,
    access: &DocumentAccess,
    cache: &mut crate::uri::AccessCache,
) -> Result<(), LspError> {
    let Some(diagnostics) = value
        .pointer_mut("/params/diagnostics")
        .and_then(Value::as_array_mut)
    else {
        return Ok(());
    };
    let mut kept = Vec::with_capacity(diagnostics.len());
    for diagnostic in diagnostics.drain(..) {
        let mut probe = diagnostic.clone();
        match crate::uri::normalize_cached(&mut probe, access, cache, 0).await {
            Ok(()) => kept.push(diagnostic),
            Err(LspError::OutsideProject) => {
                tracing::debug!("dropped a diagnostic pointing outside the project");
            }
            Err(error) => return Err(error),
        }
    }
    *diagnostics = kept;
    Ok(())
}
