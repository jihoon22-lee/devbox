use super::state::Services;
use devbox_projects::{
    FilesError, FilesService, OpenSourceEditor, SourceEditor, SourceEditorOpened, editor_arguments,
};
use devbox_protocol::Fail;
use std::{process::Stdio, sync::Arc, time::Duration};
use tokio::process::Command;
pub(super) async fn open(
    s: Arc<Services>,
    p: OpenSourceEditor,
) -> Result<SourceEditorOpened, Fail<FilesError>> {
    let path = FilesService::new(s.documents.clone())
        .external_path(&p.key)
        .await?;
    let Some(mut command) = editor_command(p.editor, &path, super::distro::local_distro()).await
    else {
        return Ok(SourceEditorOpened {
            opened: false,
            path,
        });
    };
    let opened = tokio::time::timeout(
        Duration::from_secs(8),
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status(),
    )
    .await
    .is_ok_and(|result| result.is_ok_and(|status| status.success()));
    Ok(SourceEditorOpened { opened, path })
}

async fn editor_command(
    editor: SourceEditor,
    path: &str,
    distro: impl Future<Output = Option<String>>,
) -> Option<Command> {
    let distro = if matches!(editor, SourceEditor::Zed) {
        None
    } else {
        distro.await
    };
    let (program, args) = editor_arguments(editor, distro.as_deref(), path).ok()?;
    let mut command = Command::new(program);
    command.args(args);
    Some(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn opening_in_an_editor_uses_the_same_distribution() {
        for editor in [SourceEditor::Code, SourceEditor::Cursor] {
            let command = editor_command(editor, "/work/file", async { Some("Ubuntu".into()) })
                .await
                .expect("editor");
            assert!(
                command
                    .as_std()
                    .get_args()
                    .eq(["--remote", "wsl+Ubuntu", "/work/file"])
            );
            assert!(
                editor_command(editor, "/work/file", async { None })
                    .await
                    .is_none()
            );
        }
    }
}
