use super::*;

/// A terminal approval covers the actual directory and the names visible at confirmation.
/// An older record without directory evidence cannot confer permission on its replacement.
pub(in crate::chat) fn terminal_files(
    task: &AgentTask,
    home: &Path,
    family: Family,
    profile: &crate::profile::ToolProfile,
    record: &ChatRecord,
) -> Result<(AskTrust, bool, bool)> {
    let work = Path::new(&task.workdir);
    let found = Found::look(adapter::tool(family), work, work, home, &profile.command)
        .map_err(|_| crate::chat::terminal_policy::changed())?;
    if Path::new(&found.owner) != work {
        return Err(crate::chat::terminal_policy::changed().into());
    }
    let ask_each_time = found.files.ask_each_time || !found.files.unresolved.is_empty();
    let allowed = record.folder_identity.as_ref() == Some(&found.id)
        && record.folder == found.owner
        && !ask_each_time
        && record.trust.as_ref().is_some_and(|given| {
            given.settings == FolderSettings::Use
                && found
                    .files
                    .files
                    .iter()
                    .all(|file| given.shown.contains(file))
        });
    let digest = found.digest(&record.tool)?;
    Ok((
        found.question(digest, profile.label.clone(), task.location),
        allowed,
        ask_each_time,
    ))
}
