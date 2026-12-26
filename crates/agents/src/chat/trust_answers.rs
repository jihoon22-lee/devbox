//! A request has one answer to route across all current targets and the parent.
use super::*;

/// Only a matching question consumes the reply. If all questions reuse saved
/// choices, show a current question again instead of silently losing a refusal.
#[derive(Clone)]
pub(crate) struct Answers {
    pub(crate) pending: Option<TrustAnswer>,
    current: Option<AskTrust>,
}

impl Answers {
    pub(crate) fn new(answer: TrustAnswer) -> Self {
        Self {
            pending: Some(answer),
            current: None,
        }
    }

    fn take(&mut self, found: &Found, digest: &str) -> Option<TrustAnswer> {
        let reply = self.pending.as_ref()?;
        if reply.digest == digest {
            return self.pending.take();
        }
        self.current = Some(found.question(digest.to_owned()));
        None
    }

    pub(crate) fn finish(&self) -> Result<()> {
        if self.pending.is_some() {
            let question = self.current.clone().ok_or(AgentsError::InvalidInput)?;
            Trust::Ask(question).used()?;
        }
        Ok(())
    }
}

impl AgentsService {
    pub(crate) async fn trust_or_ask(
        &self,
        open: ToOpen<'_>,
        route: Option<&mut Answers>,
    ) -> Result<Trust> {
        self.resolve_trust(open, None, false, route, false).await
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
        self.resolve_trust(open, answer, ask_again, None, false).await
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
        let name = open.answered_for()?;
        let found = self.settings_files(tool, &open).await?;
        // A durable answer may have changed since admission. Only replay a one-time answer.
        let answer = answer.filter(|_| !last || found.files.ask_each_time);
        let multiple = route.is_some();
        let mut given = None;
        let mut once = None;
        let settings = if found.names.is_empty() && !found.files.asks && found.files.unresolved.is_empty() {
            // The last file may have disappeared while a question was open.
            if let Some(route) = route
                && route.pending.is_some()
                && route.current.is_none()
            {
                let _ = route.take(&found, &found.digest(&name)?);
            }
            FolderSettings::NotAsked
        } else {
            let digest = found.digest(&name)?;
            let answer = match route {
                Some(route) => route.take(&found, &digest),
                None => answer,
            };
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
                    let mut question = found.question(digest);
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
                    return Ok(Trust::Ask(question));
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
                let digest = found.digest(&name)?;
                return Ok(Trust::Ask(found.question(digest)));
            }
        }
        Ok(Trust::Ready {
            settings,
            shown: found.files.files,
            once,
        })
    }
}
