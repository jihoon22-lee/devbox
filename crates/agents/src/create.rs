use crate::{
    chat::launch::unusable,
    command_path::ResolvedCommand,
    model::*,
    profile::ToolProfile,
    reserve::{NewBranch, NewTask},
    service::{AgentsService, Result},
};
use devbox_harness::{
    adapter::{self, Family},
    model::ChosenSettings,
};
use devbox_projects::{Project, trust::SetupSnapshot};
use devbox_protocol::Fail;
use std::{collections::HashSet, path::Path, sync::Arc};

impl AgentsService {
    pub async fn create(self: &Arc<Self>, p: CreateAgentTask) -> Result<AgentTask> {
        let snapshot = self
            .projects
            .setup_snapshot(&p.project_id)
            .await
            .map_err(project_trust_failure)?;
        self.create_with_snapshot(p, snapshot).await
    }

    /// Composite launch supplies the same approved configuration as its terminals.
    pub async fn create_with_snapshot(
        self: &Arc<Self>,
        p: CreateAgentTask,
        snapshot: devbox_projects::trust::SetupSnapshot,
    ) -> Result<AgentTask> {
        crate::limits::input(&p.prompt)?;
        let title = crate::plan::checked_title(&p.title)?.to_owned();
        // A branch name the client gave is checked like the title, before anything is looked up or
        // reserved. It names the branch of a work folder, so a task without one has nothing to name.
        let given = match p.branch.as_deref() {
            Some(_) if !p.worktree => return Err(AgentsError::InvalidInput.into()),
            Some(name) => Some(crate::plan::explicit_slug(name)?.to_owned()),
            None => None,
        };
        // The CLI is looked up before the reservation lock, so a slow shell does not hold up
        // other starts. Its result is checked below, in its usual place.
        let profile = crate::profile::resolve(&self.profiles, &p.profile);
        let tool = match &profile {
            Some(profile) => self.resolve_tool(profile).await,
            None => Ok(None),
        };
        let _reservation = self.reservations.lock().await;
        let (project, profile, tool) = self
            .admit(
                &p.project_id,
                &p.profile,
                profile,
                tool,
                p.worktree,
                &p.prompt,
                None,
                &snapshot,
            )
            .await?;
        let repo = Path::new(&project.path);
        let base = base_branch(repo, p.base_branch).await?;
        let taken = agent_slugs(repo, p.worktree).await?;
        self.reserve(NewTask {
            handover: false,
            seat: None,
            delegation: None,
            id: new_id(),
            location: if p.worktree {
                TaskLocation::Worktree
            } else {
                TaskLocation::Project
            },
            link: Some(p.project_id),
            project: Some((project, snapshot)),
            folder: None,
            base: Some(base),
            branch: p.worktree.then_some(NewBranch { given, taken }),
            title,
            profile,
            tool,
            prompt: p.prompt,
            request: None,
            chat: None,
            once: None,
            carried: None,
        })
        .await
    }

    /// What a start in a project checks once it holds the reservation lock, in this order.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn admit(
        &self,
        project_id: &str,
        profile_id: &str,
        profile: Option<ToolProfile>,
        tool: Result<Option<ResolvedCommand>>,
        worktree: bool,
        prompt: &str,
        chat: Option<&ChosenSettings>,
        snapshot: &SetupSnapshot,
    ) -> Result<(Project, ToolProfile, Option<ResolvedCommand>)> {
        let project = self
            .projects
            .get(project_id)
            .await
            .map_err(|e| Fail::Internal(format!("agent project: {e:?}")))?
            .ok_or_else(|| AgentsError::ProjectNotFound {
                id: project_id.into(),
            })?;
        let (profile, tool) = self.admit_tool(profile_id, profile, tool, worktree, prompt, chat)?;
        if snapshot.project_id() != project_id || snapshot.canonical_path() != project.path {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        Ok((project, profile, tool))
    }

    /// The checks of `admit` that need no project, which every start makes.
    pub(crate) fn admit_tool(
        &self,
        profile_id: &str,
        profile: Option<ToolProfile>,
        tool: Result<Option<ResolvedCommand>>,
        worktree: bool,
        prompt: &str,
        chat: Option<&ChosenSettings>,
    ) -> Result<(ToolProfile, Option<ResolvedCommand>)> {
        let profile = profile.ok_or_else(|| AgentsError::ProfileNotFound {
            id: profile_id.into(),
        })?;
        // A missing CLI ends the start here, before any task, branch or worktree exists.
        let tool = tool?;
        match chat {
            // The command-line checks of a first instruction do not apply: it goes over a pipe.
            Some(settings) => chat_admit(&profile, settings, prompt)?,
            None => {
                // Only into a work folder's task does devbox paste the prompt itself.
                if worktree {
                    crate::first_instruction::admit(&profile, prompt)?;
                }
                crate::prompt_arg::admit(&profile, prompt)?;
            }
        }
        Ok((profile, tool))
    }

    /// A link gives no rights (see `owner`), so it only has to name a project.
    pub(crate) async fn linked_project(&self, id: &str) -> Result<()> {
        self.projects
            .get(id)
            .await
            .map_err(|e| Fail::Internal(format!("agent project: {e:?}")))?
            .ok_or_else(|| AgentsError::ProjectNotFound { id: id.into() })?;
        Ok(())
    }
}

fn chat_admit(profile: &ToolProfile, settings: &ChosenSettings, prompt: &str) -> Result<()> {
    let runs = |family: &Family| unusable(*family, &profile.command).is_none();
    let family = crate::profile::chat_family(profile)
        .filter(runs)
        .ok_or_else(|| AgentsError::ChatUnsupported {
            tool: profile.label.clone(),
        })?;
    // The first instruction is sent like any other, so it is refused before a task exists.
    let slash = adapter::tool(family).features().slash_text;
    if slash && crate::chat::reads_as_command(prompt) {
        return Err(AgentsError::TextMayBeCommand {}.into());
    }
    let plain = |value: &Option<String>| crate::chat::settings::plain(value.as_deref());
    if plain(&settings.model) && plain(&settings.effort) {
        Ok(())
    } else {
        Err(AgentsError::InvalidInput.into())
    }
}

pub(crate) fn new_id() -> String {
    format!("a{}", uuid::Uuid::new_v4().simple())
}

/// Whether `id` has the shape that [`new_id`] gives. Only then may it be part of a path.
pub(crate) fn is_task_id(id: &str) -> bool {
    id.strip_prefix('a').is_some_and(|rest| {
        rest.len() == 32
            && rest
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// The branch a task starts from: the given one, or the one checked out. It must name a commit.
pub(crate) async fn base_branch(repo: &Path, given: Option<String>) -> Result<String> {
    let base = match given {
        Some(b) => b,
        None => devbox_git::current_branch(repo)
            .await
            .map_err(git_failure)?
            .ok_or(AgentsError::InvalidInput)?,
    };
    devbox_git::run::resolve(repo, &base)
        .await
        .map_err(|error| match error {
            devbox_git::GitError::Failed { .. } => AgentsError::InvalidInput.into(),
            other => git_failure(other),
        })?;
    Ok(base)
}

/// The names under `agent/` that the repository's branches already take.
pub(crate) async fn agent_slugs(repo: &Path, worktree: bool) -> Result<HashSet<String>> {
    // A branch `agent/a/b` takes `a` as well: Git cannot make `agent/a` while `agent/a/…` exists.
    let branches = devbox_git::branches(repo).await.map_err(git_failure)?;
    if worktree && branches.iter().any(|branch| branch == "agent") {
        return Err(AgentsError::BranchExists {
            branch: "agent".into(),
        }
        .into());
    }
    Ok(branches
        .into_iter()
        .filter_map(|b| {
            b.strip_prefix("agent/")?
                .split('/')
                .next()
                .map(str::to_owned)
        })
        .collect())
}

#[test]
fn ordinary_profiles_are_admitted_only_with_folder_independent_programs() {
    use crate::profile::Hooks::{Antigravity, Claude, Codex, Omp, Opencode, Pi, Synthetic};
    let mut failed = Vec::new();
    for (hooks, command, allowed) in [
        (Opencode, "opencode --log-level INFO --print-logs", true),
        (Antigravity, "nice -n 5 agy --mode plan", true),
        (Opencode, "~/bin/my-opencode --model x", true),
        (Antigravity, "env FOO=1 ~/bin/my-agy --model x", true),
        (Opencode, "${HOME}x/opencode", false),
        (Opencode, "${HOME}/bin/opencode", true),
        (Pi, "nice -n 5 pi --model x", true),
        (Pi, "~/bin/my-pi --model x", true),
        (Omp, "env A=1 ~/bin/my-omp --model x", true),
        (Omp, "omp --extension /opt/plugin.ts", true),
        (Pi, "./pi", false),
        (Omp, "bin/omp", false),
        (Pi, "env PATH=./bin:/usr/bin pi", false),
        (Omp, "nice -n 5 ./omp", false),
        (Pi, "npx @earendil-works/pi-coding-agent", false),
        (Omp, "npx @oh-my-pi/cli", false),
        (Pi, "timeout 20 pi", false),
        (Omp, "sh -c omp", false),
        (Pi, "my-pi python3.13", false),
        (Omp, "my-omp /bin/n'px'", false),
        (Pi, "pi --cwd=/other", false),
        (Omp, "omp --c'wd' /other", false),
        (Omp, "omp --extension ./mine.ts", false),
        (Omp, "omp --extension=../mine.ts", false),
        (Opencode, "npx opencode-ai", false),
        (Opencode, "env -i opencode", false),
        (Opencode, "env - opencode", false),
        (Opencode, "env --ignore-environment opencode", false),
        (Opencode, "/usr/bin/env -C /x -i opencode", false),
        (Opencode, "env --chdir /x -i FOO=1 opencode", false),
        (Opencode, "env -a name -i opencode", false),
        (Opencode, "env -u HOME -i opencode", false),
        (Opencode, "env -i HOME=$HOME PATH=$PATH opencode", false),
        (
            Opencode,
            "FOO=1 env -i ~/.opencode/bin/opencode --port 0",
            false,
        ),
        (Antigravity, "pnpm dlx agy", false),
        (Opencode, "timeout 1h ./opencode", false),
        (Antigravity, "env PATH=.:/bin agy", false),
        (Opencode, "my-script /bin/n'px'", false),
        (Antigravity, "my-script python3.13", false),
        (Opencode, "opencode --d'ir'=../other", false),
        (
            Opencode,
            "opencode --log-level INFO '../other place'",
            false,
        ),
        (Opencode, "opencode other", false),
        (Antigravity, "agy --cwd /other", false),
        (Antigravity, "agy --workspace=./other", false),
        (Antigravity, "agy --mode=plan ../other", false),
        (Opencode, "opencode --log-level --print-logs other", false),
        (Opencode, "opencode -- ../other", false),
        (Antigravity, "agy --add-dir=/other", false),
        (Antigravity, "agy --mode plan ../other", false),
        (Claude, "claude", true),
        (Claude, "/opt/bin/claude", true),
        (Claude, "'/opt/my tools/claude'", true),
        (Claude, "~/bin/claude", true),
        (Claude, "$HOME/bin/claude", true),
        (Claude, r#""${HOME}/my tools/claude""#, true),
        (Claude, r#""$HOME"/bin/claude"#, true),
        (Claude, "VAR=x claude", true),
        (Claude, "env VAR=x claude", true),
        (Claude, r#"env CLAUDE_CONFIG_DIR="$HOME/w" claude"#, true),
        (Claude, "CLAUDE_CONFIG_DIR=${HOME}/w claude", true),
        (Claude, "CLAUDE_CONFIG_DIR=~/w claude", true),
        (Claude, "exec claude", true),
        (Claude, "nice -n 5 claude", true),
        (Claude, "command claude", true),
        (Claude, "env VAR=x nice claude", true),
        (Claude, "~/bin/my-claude --model opus", true),
        (Claude, r#"my-claude --add"-dir" '../공유 폴더'"#, true),
        (Claude, "claude --add-dir /data/codex", true),
        (Synthetic, "python3 /tmp/tool.py script.json", true),
        (Claude, "npx -y @anthropic-ai/claude-code", false),
        (Claude, "npx --no-install @anthropic-ai/claude-code", false),
        (Codex, "npx --offline @openai/codex", false),
        (
            Claude,
            "env VAR=x nice -n 5 /opt/bin/npm run assistant",
            false,
        ),
        (Codex, "pnpm dlx tool", false),
        (Claude, "bunx tool", false),
        (Claude, "deno run tool", false),
        (Claude, "pipx run tool", false),
        (Claude, "uvx tool", false),
        (Codex, "timeout 1h env PATH=./bin:/usr/bin codex", false),
        (Codex, "timeout 1h ./codex", false),
        (Codex, "/usr/bin/timeout 1h mine", false),
        (Claude, "nohup my-script", false),
        (Claude, "systemd-run my-script", false),
        (Claude, "ssh host my-script", false),
        (Claude, "docker run my-script", false),
        (Claude, "cmd.exe /c my-script", false),
        (Claude, "env A=1 /bin/zsh my-script", false),
        (Claude, "python3.13 /tmp/tool.py", false),
        (Claude, "nodejs app.js", false),
        (Claude, "perl5 script", false),
        (Claude, "ruby3 script", false),
        (Claude, "php8 script", false),
        (Claude, "lua5.4 script", false),
        (Claude, "my-script /usr/bin/env VAR=1 other", false),
        (Claude, "my-script 'PATH=/bin' other", false),
        (Claude, "my-script PA'TH'+=:/bin", false),
        (Claude, "my-script HOME=/tmp", false),
        (Claude, "my-script ./co'dex'", false),
        (Claude, "my-script ~/bin/claude", false),
        (Claude, "my-script /bin/sh", false),
        (Claude, "my-script /bin/python3.11", false),
        (Claude, "my-script /bin/npx", false),
        (Claude, "my-script /bin/flock", false),
        (Claude, "my-script /bin/agy", false),
        (Claude, "my-script opencode", false),
        (Claude, "my-script pi", false),
        (Claude, "my-script omp", false),
        (Claude, "my-launcher --verbose", true),
        (Claude, "PATH=/opt/bin:$PATH claude", true),
        (Claude, r#"env PATH="$HOME/tools:${PATH}" claude"#, true),
        (Claude, "PATH=~/bin:${HOME}/bin:/bin claude", true),
        (Claude, "env PATH=/usr/bin:/bin claude", true),
        (Codex, "codex -cweb_search=live", true),
        (Codex, "codex -cfoo.cwd=here", true),
        (Codex, "codex -Cdir", false),
        (Claude, "claude -wdir", false),
        (Claude, "PATH=local:/bin claude", false),
        (Claude, "HOME=. PATH=$HOME/bin:/bin claude", false),
        (Claude, "HOME=. PATH=~/bin claude", false),
        (Claude, "PATH=/bin=$PATH claude", false),
        (Claude, "env PATH=./bin:/opt/tools claude", false),
        (Claude, "env 'PATH=/bin::/opt/bin' claude", false),
        (Claude, "env PATH=:/bin claude", false),
        (Claude, "PATH=/bin: claude", false),
        (Claude, "PATH= claude", false),
        (Claude, "PATH=/bin:$OTHER claude", false),
        (Claude, "PATH=$PATH/bin claude", false),
        (Claude, "PATH='$PATH' claude", false),
        (Claude, r#"PATH="~/bin" claude"#, false),
        (Claude, "PATH+=:./bin claude", false),
        (Claude, "env PATH=/usr/bin env PATH=. claude", false),
        (Claude, "env PATH=/bin nice -n 5 ./claude", false),
        (Claude, "exec bin/claude", false),
        (Claude, "./claude", false),
        (Claude, "bin/claude", false),
        (Claude, "'$HOME/bin/claude'", false),
        (Claude, "env --chdir=other claude", false),
        (Claude, "cd sub && claude", false),
        (Claude, "nice -n 5 env -Csub claude", false),
        (Claude, "npx --prefix other claude", false),
        (Claude, "my-launcher --cwd other", false),
        (Claude, "bash -c 'cd x && claude'", false),
    ] {
        let profile = ToolProfile {
            id: "p".into(),
            label: "p".into(),
            command: command.into(),
            hooks,
            waiting_patterns: vec![],
            prompt_arg: None,
            acp: None,
        };
        if chat_admit(&profile, &ChosenSettings::default(), "hello").is_ok() != allowed {
            failed.push((command, allowed));
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}
