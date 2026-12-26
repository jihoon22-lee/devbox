use super::*;

#[tokio::test]
async fn three_questions_are_each_asked_once() {
    let here = Here::new();
    let folder = here.at("w");
    here.write("w/.codex/config.toml", "");
    here.write("w/.claude/settings.json", "{}");
    here.write("w/.pi/settings.json", "{}");
    let next = async |given: Option<&TrustAnswer>| {
        let mut route = given.cloned().map(crate::chat::trust::Answers::new);
        for (family, command) in [
            (Family::Codex, "codex"),
            (Family::Claude, "claude"),
            (Family::Pi, "pi"),
        ] {
            let open = to_open(family, &folder, &folder, command);
            let trust = here
                .f
                .svc
                .trust_or_ask(open, route.as_mut())
                .await
                .expect("look");
            if let Trust::Ask(question) = trust {
                return Some(question);
            }
            assert!(matches!(
                trust,
                Trust::Ready {
                    settings: FolderSettings::Use,
                    ..
                }
            ));
        }
        if let Some(route) = route {
            route.finish().expect("answered a current question");
        }
        None
    };
    let first = next(None).await.expect("first");
    assert_eq!(first.files, [".codex/config.toml"]);
    let one = answer(&first, TrustChoice::Use);
    let second = next(one.as_ref()).await.expect("second");
    assert_eq!(second.files, [".claude/settings.json"]);
    let two = answer(&second, TrustChoice::Use);
    let third = next(two.as_ref()).await.expect("third");
    assert_eq!(third.files, [".pi/settings.json"]);
    let three = answer(&third, TrustChoice::Use);
    assert!(next(three.as_ref()).await.is_none());
    assert!(next(one.as_ref()).await.is_none());
    assert_eq!(here.rows().await.len(), 3);
}

#[tokio::test]
async fn a_routed_answer_for_an_unresolved_path_only_covers_that_opening() {
    let here = Here::new();
    here.write("w/readme", "");
    let folder = here.at("w");
    let open = |command| to_open(Family::Claude, &folder, &folder, command);
    let first = open(r#"claude --add-dir="./$MORE""#);
    let other = open(r#"claude --add-dir="./$OTHER""#);
    let svc = &here.f.svc;
    let asked = asks(svc.trust_or_ask(first, None).await);
    let answer = answer(&asked, TrustChoice::Use).expect("reply");
    let mut route = crate::chat::trust::Answers::new(answer.clone());
    let changed = asks(svc.trust_or_ask(other, Some(&mut route)).await);
    assert_ne!(changed.digest, asked.digest);
    route.finish().expect("same tool and owner");
    let mut route = crate::chat::trust::Answers::new(answer);
    let trust = svc
        .trust_or_ask(first, Some(&mut route))
        .await
        .expect("look");
    let (_, once) = trust.used().expect("opening");
    assert_eq!(once.expect("one opening").digest, asked.digest);
    assert!(here.rows().await.is_empty());
    asks(svc.trust_or_ask(first, None).await);
}
