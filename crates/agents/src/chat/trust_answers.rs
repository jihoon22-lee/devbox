//! A request has one answer to route across all current targets and the parent.
use super::*;

/// A reply belongs to one tool and folder, even when the files have changed.
#[derive(Clone)]
pub(crate) struct Answers {
    pub(crate) pending: Option<TrustAnswer>,
}

impl Answers {
    pub(crate) fn new(answer: TrustAnswer) -> Self {
        Self {
            pending: Some(answer),
        }
    }

    fn take(&mut self, digest: &str) -> Option<TrustAnswer> {
        let (target, _) = digest.split_once(':')?;
        self.pending.take_if(|reply| {
            reply
                .digest
                .split_once(':')
                .is_some_and(|(given, _)| given == target)
        })
    }

    pub(crate) fn finish(&self) -> Result<()> {
        if self.pending.is_some() {
            return Err(AgentsError::InvalidInput.into());
        }
        Ok(())
    }
}

impl AgentsService {
    async fn stored_answer(&self, name: &str, found: &Found) -> Result<Option<FolderAnswer>> {
        let (name, owner) = (name.to_owned(), found.owner.clone());
        self.db
            .read(move |tx| chats::folder_answer(tx, &name, &owner))
            .await
            .internal("read a folder's answer")
    }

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

    pub(crate) async fn trust_or_ask(
        &self,
        open: ToOpen<'_>,
        mut route: Option<&mut Answers>,
    ) -> Result<Trust> {
        let trust = self
            .resolve_trust(open, None, false, route.as_deref_mut(), false)
            .await?;
        // The app can send only one answer. A newly required earlier question
        // would displace a pending reply for a later target or the parent.
        if matches!(trust, Trust::Ask(_))
            && let Some(route) = route
        {
            route.finish()?;
        }
        Ok(trust)
    }

    /// Whether the tool can be opened as `open` says. An `answer` counts when its digest is that
    /// of what is found now, and is stored only when the tool can be opened with it. `ask_again`
    /// passes over the stored one.
    pub(crate) async fn folder_trust(
        &self,
        open: ToOpen<'_>,
        answer: Option<TrustAnswer>,
        ask_again: bool,
    ) -> Result<Trust> {
        self.resolve_trust(open, answer, ask_again, None, false)
            .await
    }

    pub(super) async fn resolve_trust(
        &self,
        open: ToOpen<'_>,
        answer: Option<TrustAnswer>,
        ask_again: bool,
        route: Option<&mut Answers>,
        last: bool,
    ) -> Result<Trust> {
        let tool = adapter::tool(open.family);
        let name = answer_key(open.family, open.profile, open.acp)?;
        let found = self.settings_files(tool, &open).await?;
        // A durable answer may have changed since admission. Only replay a one-time answer.
        let answer = answer.filter(|_| !last || found.files.ask_each_time);
        let multiple = route.is_some();
        let digest = found.digest(&name)?;
        let answer = match route {
            Some(route) => route.take(&digest),
            None => answer,
        };
        let question = |digest| {
            let label = crate::profile::resolve(&self.profiles, open.profile)
                .map_or_else(|| open.profile.to_owned(), |p| p.label);
            let mut question = found.question(digest, label, open.location);
            question.acp = open.acp.map(Box::from);
            if let Some([program, ..]) = open.acp
                && Path::new(program)
                    .file_name()
                    .is_some_and(|name| name == "npx")
            {
                question.note.get_or_insert_default().push_str(
                            " npx로 시작합니다. 작업 폴더에 같은 이름의 프로그램이 있으면 그것이 실행됩니다.",
                        );
            }
            Trust::Ask(question)
        };
        let mut given = None;
        let mut once = None;
        let settings = if found.names.is_empty()
            && !found.files.asks
            && found.files.unresolved.is_empty()
        {
            // The last file may have disappeared while a question was open.
            if multiple && answer.is_some_and(|a| a.digest != digest) {
                return Ok(question(digest));
            }
            FolderSettings::NotAsked
        } else {
            let choice = match answer {
                Some(answer) if answer.digest != digest => None,
                Some(answer) => {
                    if answer.answer == TrustChoice::Without && !found.files.without {
                        return Err(AgentsError::InvalidInput.into());
                    }
                    let choice = answer.answer;
                    if found.files.ask_each_time {
                        once = Some(answer);
                    } else {
                        given = Some(choice);
                    }
                    Some(choice)
                }
                None if found.files.ask_each_time => None,
                None if ask_again => {
                    // A still-open conversation may have used an earlier command of this profile.
                    if open.family == Family::Registered {
                        let profile = tool_name(open.family, open.profile);
                        let owner = found.owner.clone();
                        self.db
                            .write(move |tx| chats::drop_registered_answers(tx, &profile, &owner))
                            .await
                            .internal("take a folder's answer back")?;
                    }
                    None
                }
                None => self
                    .stored_answer(&name, &found)
                    .await?
                    .and_then(|answer| found.stored(answer)),
            };
            match choice {
                Some(TrustChoice::Use) => FolderSettings::Use,
                Some(TrustChoice::Without) => FolderSettings::Without,
                None => {
                    return Ok(question(digest));
                }
            }
        };
        let shown = &found.files.files;
        // The folder's settings or the command can override a permission. Looked at here alone:
        // of its many callers one would forget it.
        if let Some(chosen) = open.permission {
            let offered = tool.permissions(settings, shown, open.command);
            if open.family == Family::OpenCode
                && found.files.note.as_deref() == Some(adapter::opencode::MOVED)
                || !offered.iter().any(|choice| choice.value == chosen)
            {
                return Ok(Trust::NotKept);
            }
        }
        if let Some(given) = given {
            let answer = FolderAnswer {
                inode: found.id.clone(),
                answer: given,
                files: found.names.clone(),
            };
            let owner = found.owner.clone();
            let tool = name.clone();
            let (saved, _) = self
                .db
                .write(move |tx| chats::answer_folder(tx, &tool, &owner, answer, multiple))
                .await
                .internal("store a folder's answer")?;
            if !saved {
                return Ok(question(digest));
            }
        }
        Ok(Trust::Ready {
            settings,
            shown: found.files.files,
            once,
        })
    }
}
