use super::{AgentsError, AgentsService, Fail, ResolvedCommand, Result, ToolProfile};
impl AgentsService {
    /// The profile's CLI, found the way the user's terminal finds it, before anything is created.
    /// `None` when shell syntax comes before the program: that command runs as written.
    pub(crate) async fn resolve_tool(
        &self,
        profile: &ToolProfile,
    ) -> Result<Option<ResolvedCommand>> {
        self.resolve_program(profile.lookup_program(), false).await
    }

    /// The same decision for a start and for an explicit, fresh capabilities check.
    pub(crate) async fn resolve_chat_tool(
        &self,
        profile: &ToolProfile,
    ) -> Result<Option<ResolvedCommand>> {
        self.resolve_chat_tool_with(profile, false).await
    }

    pub(crate) async fn resolve_chat_tool_with(
        &self,
        profile: &ToolProfile,
        fresh: bool,
    ) -> Result<Option<ResolvedCommand>> {
        let program = match profile.acp.as_deref() {
            Some(own) => own
                .first()
                .map(|program| crate::acp_command::program(program, &self.paths.home)),
            None => profile.lookup_program(),
        };
        self.resolve_program(program, fresh).await
    }

    async fn resolve_program(
        &self,
        program: Option<String>,
        fresh: bool,
    ) -> Result<Option<ResolvedCommand>> {
        let Some(program) = program else {
            return Ok(None);
        };
        // systemd gives the daemon the settings env file's PATH, which new panes start with.
        let service_path = std::env::var_os("PATH").unwrap_or_default();
        let found = if fresh {
            self.lookups
                .lookup(&program, &service_path, &self.shell)
                .await
        } else {
            self.lookups
                .for_start(&program, &service_path, &self.shell)
                .await
        };
        found
            .map_err(|_| AgentsError::ToolUnavailable)?
            .map(Some)
            .ok_or_else(|| AgentsError::ToolMissing { command: program }.into())
    }
    /// The program of profile `id` when its CLI cannot be found the way a start looks for it.
    /// A composite launch checks each of its agents this way before it starts anything.
    pub async fn missing_tool(&self, id: &str) -> Option<String> {
        let profile = crate::profile::resolve(&self.profiles, id)?;
        match self.resolve_tool(&profile).await {
            Err(Fail::Domain(AgentsError::ToolMissing { command })) => Some(command),
            _ => None,
        }
    }
}
