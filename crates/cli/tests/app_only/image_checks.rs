use super::{ClientKind, assert_hidden, bounded, fixture};
use devbox_notes::{CheckNoteImages, NotesImagesCurrent, NotesRender, RenderNote};

#[tokio::test]
async fn image_checks_belong_to_one_rendering_channel() {
    let d = fixture();
    let root = d.home.path().join("notes");
    std::fs::create_dir_all(&root).expect("test vault");
    let data = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x02\x08\x06\0\0\0";
    std::fs::write(root.join("test.png"), data).expect("test picture");
    let reader = d.client().await;
    let request = RenderNote {
        path: Some("open.md".into()),
        text: Some(format!("![a](test.png)\n\n{}", "a".repeat(16 * 1024))),
        check_images: Some(true),
    };
    let drawing = bounded(reader.call::<NotesRender>(&request))
        .await
        .expect("render");
    let check = CheckNoteImages {
        path: "open.md".into(),
        token: drawing.image_token.expect("picture check"),
    };
    let other = d.client().await;
    assert!(
        !bounded(other.call::<NotesImagesCurrent>(&check))
            .await
            .expect("other")
            .current
    );
    assert!(
        bounded(reader.call::<NotesImagesCurrent>(&check))
            .await
            .expect("same")
            .current
    );
    let params = serde_json::json!({"path":"open.md","token":"unknown"});
    for kind in [ClientKind::Cli, ClientKind::Mcp] {
        assert_hidden(&d, kind, "notes.images_current", &params).await;
    }
    std::fs::remove_file(root.join("test.png")).expect("remove test picture");
    assert!(
        !bounded(reader.call::<NotesImagesCurrent>(&check))
            .await
            .expect("removed")
            .current
    );
}
