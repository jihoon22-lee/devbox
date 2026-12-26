use super::*;

impl AgentsService {
    /// Use the same coverage check as a chat start. A removed file needs no new approval.
    /// A reader never asks for or saves a new answer.
    async fn approved_read(
        &self,
        open: &ToOpen<'_>,
        found: &Found,
    ) -> Result<Option<FolderSettings>> {
        if found.files.ask_each_time || !found.files.unresolved.is_empty() {
            return Ok(None);
        }
        if found.names.is_empty() && !found.files.asks {
            return Ok(Some(FolderSettings::NotAsked));
        }
        let name = answer_key(open.family, open.profile, open.acp)?;
        let answer = self.stored_answer(&name, found).await?;
        let approved = answer.and_then(|answer| found.stored(answer)) == Some(TrustChoice::Use);
        Ok(approved.then_some(FolderSettings::Use))
    }

    /// A running reader that started without suppression cannot acquire it later.
    pub(in crate::chat) async fn recheck_read(&self, open: &ToOpen<'_>) -> Result<bool> {
        let found = self
            .settings_files(adapter::tool(open.family), open)
            .await?;
        Ok(self.approved_read(open, &found).await?.is_some())
    }

    /// Prefer suppression. Otherwise check the stored answer again before naming the folder.
    pub(in crate::chat) async fn read_settings(
        &self,
        open: &ToOpen<'_>,
    ) -> Result<Option<ReadSettings>> {
        let tool = adapter::tool(open.family);
        let found = self.settings_files(tool, open).await?;
        let recheck = !found.files.without;
        let trust = if recheck {
            let Some(settings) = self.approved_read(open, &found).await? else {
                return Ok(None);
            };
            settings
        } else {
            FolderSettings::Without
        };
        let shown = found.files.files;
        let (work, home) = (open.work.to_owned(), self.paths.home.clone());
        let command = open.command.to_owned();
        let make = move || {
            let open = Open {
                folder: work.clone(),
                shown,
                trust,
                ..Open::default()
            };
            tool.environment(&place(&work, &home, &command), &open)
        };
        let kind = match call_tool(Instant::now() + self.opening_limit(), make).await {
            Ok(Ok(variables)) => return Ok(Some(ReadSettings { variables, recheck })),
            Ok(Err(error)) => format!("{:?}", error.kind()),
            Err(error) => format!("{error:?}"),
        };
        tracing::warn!(kind, "no variables for a tool that is only read");
        Ok(None)
    }
}
