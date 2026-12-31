//! Note writes (create, delete to `.trash/`, restore, attach) and rendering.
//! Every write is a `devbox-documents` CAS or no-replace operation.
use crate::R;
use crate::attachments::{self, AssetError, MAX_ASSET_BYTES};
use crate::insert_model::InsertPlace;
use crate::links::{join_relative, percent_decode};
use crate::model::*;
use crate::reading::{self, Reading};
use crate::render::{Budget, ImageResult, RESPONSE_BUDGET};
use crate::service::{NotesService, VAULT, docs_fail, invalid};
use crate::templates::{self, TemplateInput};
use crate::vault::{self, MAX_TITLE_BYTES, hidden};
use data_encoding::BASE64;
use devbox_documents::{DiskRev, DocKind, DocumentsError, NOTE_LIMIT};
use devbox_protocol::{Done, Fail, Internal};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const MAX_TRIES: usize = 100;

fn image_problem(e: AssetError) -> Fail<NotesError> {
    let problem = match e {
        AssetError::EmptyInput => ImageProblem::Empty,
        AssetError::TooLarge => ImageProblem::TooLarge,
        AssetError::UnsupportedFormat => ImageProblem::Unsupported,
        AssetError::InvalidDimensions => ImageProblem::Dimensions,
        AssetError::InvalidNotePath => return NotesError::InvalidInput.into(),
        _ => return Fail::Internal("attachment name".into()),
    };
    NotesError::InvalidImage { problem }.into()
}
pub(crate) fn template_problem(problem: TemplateProblem) -> Fail<NotesError> {
    NotesError::InvalidTemplate { problem }.into()
}

/// The actual path and rendered prefix, kept together through preview and each collision retry.
#[derive(Clone)]
#[cfg_attr(test, derive(Debug))]
pub struct InsertCandidate {
    pub path: String,
    /// Empty for an existing note. Its contents never enter the check for a new note.
    pub start: String,
}

impl InsertCandidate {
    pub fn display_title(&self) -> String {
        let (meta, _) = crate::frontmatter::parse(&self.start);
        crate::index::title_of(&meta, &self.path)
    }
}

/// A new note whose name, folder and template are checked. Nothing of it is written yet.
pub(crate) struct NewNote {
    /// The wanted path, before any suffix.
    path: String,
    title: String,
    template: Option<String>,
    date: String,
    time: String,
    pc: String,
}

impl NewNote {
    /// The `n`th path (1 to 100) and the text a note at it starts with.
    pub(crate) fn candidate(&self, n: usize) -> R<(String, String)> {
        let path = vault::with_suffix(&self.path, n);
        let text = match &self.template {
            None => format!("# {}\n", self.title),
            Some(content) => {
                let input = TemplateInput {
                    target: path.clone(),
                    title: self.title.clone(),
                    date: self.date.clone(),
                    time: self.time.clone(),
                    pc: self.pc.clone(),
                };
                templates::render(content, &input).map_err(template_problem)?
            }
        };
        Ok((path, text))
    }
}

/// Where a note with this title goes, before any suffix, and the title without the spaces
/// around it.
pub(crate) fn new_path(folder: &str, title: &str) -> R<(String, String)> {
    let title = title.trim();
    if !vault::valid_folder(folder)
        || title.is_empty()
        || title.len() > MAX_TITLE_BYTES
        || title.chars().any(char::is_control)
    {
        return Err(NotesError::InvalidName.into());
    }
    let name = vault::note_file_name(title).ok_or(NotesError::InvalidName)?;
    Ok((vault::join(folder, &name), title.to_owned()))
}

impl NotesService {
    pub async fn create(&self, p: CreateNote) -> R<CreatedNote> {
        let new = self
            .new_note(&p.folder, &p.title, p.template.as_deref())
            .await?;
        self.write_new(|n| new.candidate(n)).await
    }
    /// Writes a new note at the first candidate (1 to 100) whose name nothing has, and has
    /// the index know it.
    pub(crate) async fn write_new(
        &self,
        candidate: impl Fn(usize) -> R<(String, String)>,
    ) -> R<CreatedNote> {
        let (root, dev, ino) = self
            .vault_identity()
            .await
            .map_err(|_| NotesError::OutOfVault)?;
        self.ensure_vault().await?;
        // Hold the last available slot through publication and its index update.
        let mut partial = self.s.update.lock().await;
        if self
            .s
            .index
            .at_capacity()
            .await
            .internal("read note index")?
        {
            return Err(NotesError::NoteLimit.into());
        }
        for n in 1..=MAX_TRIES {
            let (path, text) = candidate(n)?;
            if !vault::valid_note_path(&path) {
                return Err(NotesError::InvalidName.into());
            }
            match self
                .s
                .docs
                .create_selected_note(&self.key(&path), (&root, dev, ino), &text)
                .await
            {
                Ok(rev) => {
                    self.refresh_locked(vec![path.clone()], &mut partial)
                        .await?;
                    return Ok(CreatedNote { path, rev });
                }
                Err(Fail::Domain(DocumentsError::Exists)) => continue,
                Err(e) => return Err(docs_fail(e)),
            }
        }
        Err(NotesError::Exists.into())
    }
    pub(crate) async fn new_note(
        &self,
        folder: &str,
        title: &str,
        template: Option<&str>,
    ) -> R<NewNote> {
        let (path, title) = new_path(folder, title)?;
        let template = match template {
            None => None,
            Some(name) => Some(self.template_text(name).await?),
        };
        let (date, time) = (self.s.today)();
        Ok(NewNote {
            path,
            title,
            template,
            date,
            time,
            pc: (self.s.pc)().await,
        })
    }
    /// Where a text would go now: an existing note with its version on disk, or the first free
    /// name of a new one, which is not taken by asking.
    pub async fn insert_target(
        &self,
        place: &InsertPlace,
    ) -> R<(InsertCandidate, Option<DiskRev>)> {
        match place {
            InsertPlace::Existing { path } => {
                let note = self.read(NotePath { path: path.clone() }).await?;
                self.at_its_real_place(path).await?;
                Ok((
                    InsertCandidate {
                        path: note.path,
                        start: String::new(),
                    },
                    Some(note.rev),
                ))
            }
            InsertPlace::New {
                folder,
                title,
                template,
            } => {
                let new = self.new_note(folder, title, template.as_deref()).await?;
                let (_, candidate) = self.free_candidate(&new, 1).await?;
                Ok((candidate, None))
            }
        }
    }
    /// A note is confirmed at the very path that was written, so no part of it may be a link.
    async fn at_its_real_place(&self, path: &str) -> R<()> {
        let (vault, path) = (self.vault().to_path_buf(), PathBuf::from(path));
        let is_link = |at: PathBuf| at.symlink_metadata().is_ok_and(|m| m.is_symlink());
        let linked = tokio::task::spawn_blocking(move || {
            let mut parts = path.ancestors().filter(|part| *part != Path::new(""));
            parts.any(|part| is_link(vault.join(part)))
        })
        .await
        .internal("look for links on a note's path")?;
        match linked {
            true => Err(NotesError::ThroughLink.into()),
            false => Ok(()),
        }
    }
    /// The first candidate from the `from`th on whose name nothing has, with its number. A folder
    /// or a link has a name too.
    pub(crate) async fn free_candidate(
        &self,
        new: &NewNote,
        from: usize,
    ) -> R<(usize, InsertCandidate)> {
        for n in from..=MAX_TRIES {
            let (path, text) = new.candidate(n)?;
            match self.s.docs.stat_entry(&self.key(&path)).await {
                Ok(_) => continue,
                Err(Fail::Domain(DocumentsError::NotFound)) => {
                    self.at_its_real_place(&path).await?;
                    return Ok((n, InsertCandidate { path, start: text }));
                }
                Err(e) => return Err(docs_fail(e)),
            }
        }
        Err(NotesError::Exists.into())
    }
    /// `YYYY-MM-DD HH:MM` now, local.
    pub fn now_minute(&self) -> String {
        let (date, time) = (self.s.today)();
        format!("{date} {time}")
    }
    async fn template_text(&self, name: &str) -> R<String> {
        let path = format!("{}/{name}.md", self.s.settings.templates_folder);
        let not_found = || template_problem(TemplateProblem::NotFound);
        if name.contains(['/', '\\']) || !vault::valid_note_path(&path) {
            return Err(not_found());
        }
        let doc = self
            .s
            .docs
            .read_disk(&self.key(&path), DocKind::Note)
            .await
            .map_err(|_| not_found())?;
        let text = doc.text.ok_or_else(not_found)?;
        if text.len() > templates::MAX_TEMPLATE_CONTENT_BYTES {
            return Err(template_problem(TemplateProblem::InvalidContent));
        }
        Ok(text)
    }

    pub async fn delete(&self, p: NotePath) -> R<Trashed> {
        if !vault::valid_note_path(&p.path) {
            return invalid();
        }
        if self.rename_holds(&p.path) {
            return Err(NotesError::Busy.into());
        }
        let (date, _) = (self.s.today)();
        for n in 1..=MAX_TRIES {
            let trash = vault::trash_path(&date, &p.path, n);
            match self
                .s
                .docs
                .trash_file(&self.key(&p.path), &self.key(&trash))
                .await
            {
                Ok(_) => {
                    self.refresh(vec![p.path.clone()]).await?;
                    return Ok(Trashed { trash_path: trash });
                }
                Err(Fail::Domain(DocumentsError::Exists)) => continue,
                Err(e) => return Err(docs_fail(e)),
            }
        }
        Err(NotesError::Exists.into())
    }
    pub async fn restore(&self, p: RestoreNote) -> R<Done> {
        // Only a trashed note file comes back (never a date folder or other file);
        // `documents` also refuses anything but a regular file.
        if !devbox_documents::in_trash(&p.trash_path)
            || !vault::is_note(&p.trash_path)
            || !vault::valid_note_path(&p.path)
        {
            return invalid();
        }
        if self.rename_holds(&p.path) {
            return Err(NotesError::Busy.into());
        }
        self.s
            .docs
            .restore_entry(&self.key(&p.trash_path), &self.key(&p.path))
            .await
            .map_err(docs_fail)?;
        self.refresh(vec![p.path]).await?;
        Ok(Done {
            rev: self.rev().to_string(),
        })
    }

    pub async fn attach(&self, p: AttachImage) -> R<Attached> {
        if !vault::valid_note_path(&p.note_path) || p.name.len() > 255 || p.name.contains('\0') {
            return invalid();
        }
        // base64 of the 2 MiB limit, with padding.
        if p.data.len() > MAX_ASSET_BYTES.div_ceil(3) * 4 {
            let problem = ImageProblem::TooLarge;
            return Err(NotesError::InvalidImage { problem }.into());
        }
        let bytes = BASE64.decode(p.data.as_bytes()).map_err(|_| {
            let problem = ImageProblem::Encoding;
            NotesError::InvalidImage { problem }
        })?;
        let format = attachments::inspect(&bytes).map_err(image_problem)?;
        let hash = attachments::content_hash_hex(&bytes);
        let path =
            attachments::asset_relative_path(&hash, &p.name, format).map_err(image_problem)?;
        let markdown = attachments::markdown_link(&p.note_path, &path).map_err(image_problem)?;
        let key = self.key(&path);
        match self.s.docs.create_bytes(&key, &bytes).await {
            Ok(_) => {}
            // Same name means same hash prefix and name: reuse it when the bytes match.
            Err(Fail::Domain(DocumentsError::Exists)) => {
                let existing = self.s.docs.read_bytes(&key, MAX_ASSET_BYTES as u64).await;
                match existing.map_err(docs_fail)? {
                    Some((_, same)) if same == bytes => {}
                    _ => return Err(NotesError::Exists.into()),
                }
            }
            Err(e) => return Err(docs_fail(e)),
        }
        Ok(Attached { path, markdown })
    }

    pub async fn render(&self, p: RenderNote) -> R<RenderedNote> {
        self.render_for(p, None).await
    }

    pub async fn render_for(
        &self,
        p: RenderNote,
        owner: Option<devbox_protocol::stream::ChannelGeneration>,
    ) -> R<RenderedNote> {
        if let Some(path) = &p.path
            && !vault::valid_note_path(path)
        {
            return invalid();
        }
        let check_images = p.check_images == Some(true)
            && p.text.as_ref().is_some_and(|text| text.len() >= 16 * 1024);
        let text = match (p.text, p.path.as_deref()) {
            (Some(text), _) => {
                if text.contains('\0') {
                    return invalid();
                }
                if text.len() as u64 > NOTE_LIMIT {
                    return Err(NotesError::TooLarge { limit: NOTE_LIMIT }.into());
                }
                text
            }
            (None, Some(path)) => {
                let doc = self.s.docs.read_disk(&self.key(path), DocKind::Note).await;
                let doc = doc.map_err(docs_fail)?;
                match (doc.rev, doc.text) {
                    (None, _) => return Err(NotesError::NotFound.into()),
                    (Some(_), None) => {
                        return Err(NotesError::TooLarge { limit: NOTE_LIMIT }.into());
                    }
                    (Some(_), Some(text)) => text,
                }
            }
            (None, None) => return invalid(),
        };
        let too_large = |_| NotesError::TooLarge {
            limit: RESPONSE_BUDGET as u64,
        };
        // The blocking worker parses the body once and never waits for vault I/O.
        let step = tokio::task::spawn_blocking(move || reading::begin(text, Budget::default()))
            .await
            .internal("join note render")?
            .map_err(too_large)?;
        let ((html, mermaid), image_token) = match step {
            Reading::Ready(result) => (result, None),
            Reading::Load(sources, mut pending) => {
                let inputs = p
                    .path
                    .as_deref()
                    .filter(|_| check_images)
                    .and_then(|path| self.image_inputs(path, &sources, owner));
                let images = self.load_images(p.path.as_deref(), sources).await;
                let (drawing, checked) = tokio::task::spawn_blocking(move || {
                    let checked = match inputs {
                        Some(i) => pending.fingerprint(&i, &images)?.map(|hash| (i, hash)),
                        None => None,
                    };
                    pending.finish(&images).map(|drawing| (drawing, checked))
                })
                .await
                .internal("join note render")?
                .map_err(too_large)?;
                (
                    drawing,
                    checked.and_then(|(i, hash)| self.remember_images(i, hash)),
                )
            }
        };
        Ok(RenderedNote {
            html,
            mermaid,
            image_token,
        })
    }
    /// Loads local images in document order until the inline budget is spent or
    /// [`reading::MAX_IMAGES`] distinct images were seen; every later image gets a `budget`
    /// notice without being read.
    pub(crate) async fn load_images(
        &self,
        from: Option<&str>,
        sources: Vec<String>,
    ) -> HashMap<String, ImageResult> {
        let mut out = HashMap::with_capacity(sources.len());
        let (mut spent, mut full) = (0, false);
        for src in sources {
            if full {
                out.insert(src, ImageResult::Budget);
                continue;
            }
            let result = match self.load_image(from, &src).await {
                ImageResult::Inlined(uri) => {
                    let cost = uri
                        .split_once(',')
                        .map_or(uri.len(), |(_, data)| data.len());
                    if spent + cost > Budget::default().images {
                        full = true;
                        ImageResult::Budget
                    } else {
                        spent += cost;
                        ImageResult::Inlined(uri)
                    }
                }
                other => other,
            };
            out.insert(src, result);
        }
        out
    }
    async fn load_image(&self, from: Option<&str>, src: &str) -> ImageResult {
        let lower = src.trim().to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("//")
        {
            return ImageResult::RemoteBlocked;
        }
        let local = !src.contains(':') && !src.starts_with('/') && !src.contains('\\');
        let path = percent_decode(src.split(['#', '?']).next().unwrap_or(""))
            .filter(|_| local)
            .and_then(|src| join_relative(from, &src));
        let Some(path) = path.filter(|p| !hidden(p)) else {
            return ImageResult::OutsideRoot;
        };
        match self
            .s
            .docs
            .read_bytes(&self.key(&path), MAX_ASSET_BYTES as u64)
            .await
        {
            Ok(Some((key, bytes))) if key.root == VAULT => {
                match attachments::detect_format(&bytes) {
                    Some(format) => ImageResult::Inlined(format!(
                        "data:{};base64,{}",
                        format.mime(),
                        BASE64.encode(&bytes)
                    )),
                    None => ImageResult::NotFound,
                }
            }
            Ok(Some(_)) => ImageResult::OutsideRoot,
            Ok(None) => ImageResult::NotFound,
            Err(Fail::Domain(DocumentsError::TooLarge { .. })) => ImageResult::TooLarge,
            Err(Fail::Domain(DocumentsError::OutOfScope | DocumentsError::InvalidInput)) => {
                ImageResult::OutsideRoot
            }
            Err(_) => ImageResult::NotFound,
        }
    }
}

#[cfg(test)]
mod render_work {
    use crate::reading::MAX_IMAGES;

    fn sources(body: &str) -> Vec<String> {
        match crate::reading::begin(body.to_owned(), crate::render::Budget::default())
            .expect("read")
        {
            crate::reading::Reading::Ready(_) => Vec::new(),
            crate::reading::Reading::Load(sources, _) => sources,
        }
    }

    #[test]
    fn image_work_depends_on_distinct_sources_not_the_number_of_sections() {
        let text = "## 절\n\n![그림](attachments/pic.png)\n\n".repeat(4036);
        let items = sources(&text);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0], "attachments/pic.png");
        let text: String = (0..MAX_IMAGES + 4)
            .map(|i| format!("![x]({i}.png)\n"))
            .collect();
        let items = sources(&text);
        assert_eq!(items.len(), MAX_IMAGES);
        assert_eq!(items.last(), Some(&format!("{}.png", MAX_IMAGES - 1)));
    }

    #[test]
    fn image_work_uses_markdown_references_footnotes_and_document_order() {
        let text = r"![처음][pic] ![두 번][pic] \![escape](no.png) [^one]

![short] ![inline](third.png)

`![code](skip.png)`

[^one]: ![foot](fourth.png)

[short]: second.png
[pic]: first.png
";
        assert_eq!(
            sources(text),
            ["first.png", "second.png", "third.png", "fourth.png"]
        );
        assert!(sources(r"\![no](one.png) `![code](two.png)`").is_empty());
        assert!(sources("[link](doc.md) and [!note]\n").is_empty());
    }
}
