use crate::fixture::*;
use crate::*;
use std::fs;

const FORMATS: [(Eol, bool); 4] = [
    (Eol::Lf, false),
    (Eol::Lf, true),
    (Eol::Crlf, false),
    (Eol::Crlf, true),
];

fn encoded(text: &str, (eol, bom): (Eol, bool)) -> Vec<u8> {
    let prefix = if bom { "\u{feff}" } else { "" };
    let sep = if eol == Eol::Crlf { "\r\n" } else { "\n" };
    format!("{prefix}{text}{sep}end{sep}").into_bytes()
}

#[tokio::test]
async fn saves_use_the_format_of_the_compared_revision_for_notes_and_code() -> T {
    let mut mismatches = Vec::new();
    for kind in [DocKind::Note, DocKind::Code] {
        for initial in FORMATS {
            for new_format in FORMATS {
                let fx = Fx::new();
                let (root, dir, name) = match kind {
                    DocKind::Note => ("vault", &fx.vault, "a.md"),
                    DocKind::Code => ("project:p", &fx.project, "a.rs"),
                };
                let file = dir.join(name);
                fs::write(&file, encoded("initial", initial))?;
                let key = DocKey {
                    root: root.into(),
                    path: name.into(),
                };
                let doc = fx
                    .svc
                    .claim(
                        Default::default(),
                        ClaimDocument {
                            key: key.clone(),
                            policy: DocPolicy { kind },
                            window_id: "w".into(),
                        },
                    )
                    .await
                    .expect("claim")
                    .expect("live lease");
                fs::write(&file, encoded("outside", new_format))?;
                let disk = fx.svc.read_disk(&key, kind).await.expect("reload");
                fx.svc
                    .save(save(&doc, disk.rev, "편집\nend\n"))
                    .await
                    .expect("current base");
                if fs::read(&file)? != encoded("편집", new_format) {
                    mismatches.push((kind, initial, new_format));
                }
            }
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} of 32 formats lost: {mismatches:?}",
        mismatches.len()
    );
    Ok(())
}

#[tokio::test]
async fn changed_format_applies_to_the_on_disk_limit_and_rewrite_preflight() -> T {
    let (fx, root) = fixture_with_note("a.md", "old\n");
    let doc = claimed(&fx.svc, "a.md", "writer").await;
    let path = root.join("a.md");
    let bytes = encoded("outside", (Eol::Crlf, true));
    fs::write(&path, &bytes)?;
    let disk = fx
        .svc
        .read_disk(&key("a.md"), DocKind::Note)
        .await
        .expect("read");
    let text = "\n".repeat(NOTE_LIMIT as usize / 2);
    let result = fx
        .svc
        .validate_note_rewrite(&doc.key, doc.lease_id.as_deref().expect("lease"), &text)
        .await;
    let saved = fx.svc.save(save(&doc, disk.rev, &text)).await;
    assert_eq!(
        domain(result),
        DocumentsError::TooLarge { limit: NOTE_LIMIT }
    );
    assert_eq!(
        domain(saved),
        DocumentsError::TooLarge { limit: NOTE_LIMIT }
    );
    assert_eq!(fs::read(path)?, bytes);
    Ok(())
}

#[tokio::test]
async fn shrinking_a_document_uses_its_existing_format_before_applying_the_output_limit() -> T {
    let (fx, _) = fixture_with_note("a.md", "\u{feff}longer than output\r\n");
    let key = key("a.md");
    let disk = fx.svc.read_disk(&key, DocKind::Note).await.expect("read");
    fx.svc
        .write_disk_within(&key, disk.rev, Expect::Present, "x\n", 6)
        .await
        .expect("six encoded bytes");
    assert_eq!(fx.read("a.md"), "\u{feff}x\r\n");
    Ok(())
}

#[tokio::test]
async fn explicit_replacement_of_unreadable_data_keeps_the_editors_encoding() -> T {
    let mut failures = vec![];
    for (name, replacement) in [
        ("binary", "\u{feff}\0\r\n".to_string()),
        (
            "oversize",
            format!("\u{feff}{}\r\n", "x".repeat(NOTE_LIMIT as usize)),
        ),
        ("wire", format!("\u{feff}{}\r\n", "\u{1}".repeat(300))),
        ("encoding", "invalid encoding".into()),
    ] {
        let fx = Fx::with(|config| config.max_wire_text = 1024);
        fx.write("a.md", "old\n");
        let doc = claimed(&fx.svc, "a.md", "writer").await;
        if name == "encoding" {
            fs::write(fx.vault.join("a.md"), b"\xff\r\n")?;
        } else {
            fx.write("a.md", &replacement);
        }
        let disk = fx
            .svc
            .read_disk(&key("a.md"), DocKind::Note)
            .await
            .expect("read");
        assert!(disk.read_only.is_some(), "{name}");
        fx.svc
            .save(save(&doc, disk.rev, "mine\n"))
            .await
            .expect("explicit choice");
        if fx.read("a.md") != "mine\n" {
            failures.push(name);
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
    Ok(())
}

#[tokio::test]
async fn stale_save_after_reformatting_does_not_replace_the_newer_file() -> T {
    let (fx, root) = fixture_with_note("a.md", "old\n");
    let doc = claimed(&fx.svc, "a.md", "writer").await;
    let path = root.join("a.md");
    fs::write(&path, encoded("outside", (Eol::Crlf, true)))?;
    let disk = fx
        .svc
        .read_disk(&key("a.md"), DocKind::Note)
        .await
        .expect("read");
    fs::write(&path, "even newer\n")?;
    let saved = fx.svc.save(save(&doc, disk.rev, "mine\n")).await;
    assert!(matches!(
        domain(saved),
        DocumentsError::Conflict { rev: Some(_) }
    ));
    assert_eq!(fx.read("a.md"), "even newer\n");
    Ok(())
}

#[tokio::test]
async fn look_holder_save_rejects_an_oversized_replacement() -> T {
    let (fx, root) = fixture_with_note("a.md", "old\n");
    let doc = claimed(&fx.svc, "a.md", "writer").await;
    let disk = fx.svc.read_exact_note(&key("a.md")).await.expect("read").0;
    let file = fs::OpenOptions::new().write(true).open(root.join("a.md"))?;
    file.set_len(NOTE_LIMIT * 8)?;
    let saved = fx.svc.save(save(&doc, disk.rev, "mine\n")).await;
    assert_eq!(domain(saved), DocumentsError::Conflict { rev: None });
    assert_eq!(file.metadata()?.len(), NOTE_LIMIT * 8);
    Ok(())
}
