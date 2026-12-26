//! A request has one answer to route across all current targets and the parent.
use super::*;

/// A reply belongs to one question, even when the files have changed.
#[derive(Clone, Default)]
pub(crate) struct Answers {
    pub(crate) pending: Option<TrustAnswer>,
    /// Only set while inspecting a target. The parent's own opening has no slot.
    pub(crate) target: Option<(usize, String)>,
}

impl Answers {
    pub(crate) fn new(answer: TrustAnswer) -> Self {
        Self {
            pending: Some(answer),
            target: None,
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

impl Found {
    /// What a stored answer says about these files. `None`: the user has to be asked.
    pub(super) fn stored(&self, answer: FolderAnswer) -> Option<TrustChoice> {
        let fits = match answer.answer {
            TrustChoice::Use => self.names.iter().all(|name| answer.files.contains(name)),
            // What came since is not read either.
            TrustChoice::Without => self.files.without,
        };
        (fits && answer.inode == self.id).then_some(answer.answer)
    }

    pub(super) fn question(
        &self,
        digest: String,
        tool: String,
        location: TaskLocation,
    ) -> AskTrust {
        let count = self.files.unresolved.len() + self.names.len();
        let listed = self.files.unresolved.iter().chain(&self.names);
        AskTrust {
            tool,
            location,
            worktree: location == TaskLocation::Worktree,
            folder: visible(&self.owner),
            more: u32::try_from(count.saturating_sub(NAMED)).unwrap_or(u32::MAX),
            files: listed.take(NAMED).map(|n| visible(n)).collect(),
            digest,
            without: self.files.without,
            note: self.files.note.clone(),
            acp: None,
        }
    }
}

impl AgentsService {
    pub(super) async fn stored_answer(
        &self,
        name: &str,
        found: &Found,
    ) -> Result<Option<FolderAnswer>> {
        let (name, owner) = (name.to_owned(), found.owner.clone());
        self.db
            .read(move |tx| chats::folder_answer(tx, &name, &owner))
            .await
            .internal("read a folder's answer")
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
        // Profiles can share a durable folder answer but ask about different files.
        let digest = if let Some((slot, target)) = route.as_ref().and_then(|r| r.target.as_ref()) {
            if found.files.ask_each_time {
                return Err(AgentsError::PairInvalid {
                    name: target.clone(),
                    why: crate::PairProblem::AskEveryTime,
                    folder: None,
                }
                .into());
            }
            let origin = serde_json::to_string(&(slot, open.profile, &name))
                .internal("encode the target of a folder question")?;
            found.digest(&origin)?
        } else {
            found.digest(&name)?
        };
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
