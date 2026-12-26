use super::{Machine, Matcher, ProjectMatch, attribute_title};

// Synthetic labels fixed before changing the matcher. The first twelve reproduce the original review.
const PROFILES: &[(&str, &str, &[&str])] = &[
    ("go", "/home/alex/go", &["go", "Gopher Lab"]),
    ("north", "/work/north/api", &["api", "주문 처리", "backend"]),
    (
        "south",
        "/work/south/api",
        &["api", "payment-core", "backend"],
    ),
    ("web", "/work/web", &["web", "프런트"]),
    ("devbox", "/work/devbox", &["devbox", "제품 콘솔"]),
    (
        "child",
        "/work/devbox/devbox-api",
        &["devbox-api", "box-api"],
    ),
    ("memo", "/work/메모", &["메모", "내 노트"]),
    ("desktop", "/mnt/c/Work Area/App", &["App", "desk.client"]),
    ("gamma", "/mnt/d/work/감마", &["감마", "공유 폴더"]),
    ("search", "/work/lib.rs", &["lib.rs", "쿼리 도구"]),
];
fn profiles() -> Vec<ProjectMatch> {
    PROFILES
        .iter()
        .map(|(id, root, names)| {
            ProjectMatch::folder(
                (*id).into(),
                (*root).into(),
                Some("Ubuntu"),
                names[1..].iter().map(|s| (*s).to_owned()).collect(),
            )
            .expect("synthetic root")
        })
        .collect()
}

#[test]
fn a_wrapped_path_is_one_unit_even_when_the_folder_name_has_separators() {
    let projects = profiles();
    for (open, close) in [
        ('"', '"'),
        ('“', '”'),
        ('\'', '\''),
        ('(', ')'),
        ('[', ']'),
        ('「', '」'),
    ] {
        for path in [
            r"C:\Elsewhere\Legacy - Web",
            "/archive/Legacy — Web",
            "/work/web - Copy",
        ] {
            let foreign = format!("{open}{path}{close}");
            assert!(
                attribute_title(&foreign, &projects).is_none(),
                "foreign path"
            );
            assert_eq!(
                attribute_title(&format!("{foreign} — 메모"), &projects)
                    .map(|p| p.project_id.as_str()),
                Some("memo")
            );
        }
        let second = format!("{open}/work/south/api{close}");
        for title in [
            format!("/work/north/api | {second}"),
            format!("{second} — /work/north/api"),
            format!("{open}/work/north/api{close} - {second}"),
        ] {
            assert!(
                attribute_title(&title, &projects).is_none(),
                "ambiguous candidate"
            );
        }
        assert_eq!(
            attribute_title(&format!("api | {second}"), &projects).map(|p| p.project_id.as_str()),
            Some("south")
        );
    }
}

#[test]
fn nested_parentheses_do_not_split_a_path_or_hide_its_registered_root() {
    let projects = profiles();
    assert!(attribute_title(r"(C:\elsewhere\Legacy (archived) - Web)", &projects).is_none());
    let row = ProjectMatch::folder(
        "archived".into(),
        "/work/web (archived)".into(),
        None,
        vec![],
    )
    .expect("fixture");
    assert!(attribute_title("(/work/web (archived)/src/other)", &[row]).is_some());
}

#[test]
fn two_explicit_paths_are_ambiguous_even_when_one_is_quoted() {
    let projects = profiles();
    assert!(attribute_title(r#"/work/north/api | "/work/south/api""#, &projects).is_none());
}

#[test]
fn filesystem_root_can_use_an_alias_without_claiming_all_paths() {
    let root = ProjectMatch::folder(
        "root".to_owned(),
        "/".to_owned(),
        Some("Ubuntu"),
        vec!["시스템 작업".to_owned()],
    )
    .expect("root with explicit alias");
    let profiles = [root];
    assert!(attribute_title("시스템 작업 — Terminal", &profiles).is_some());
    for title in ["/", "/work/other/file", "//wsl.localhost/Ubuntu/home/other"] {
        assert!(attribute_title(title, &profiles).is_none());
    }
}

#[test]
fn siblings_whose_names_continue_after_spaces_or_punctuation_are_not_children() {
    let projects = profiles();
    for title in [
        "/work/web archive/src",
        "/work/web(backup)/src",
        "/work/web,old/index",
        "/work/web]sibling",
        r"C:\Work Area\App Backup\main.ts",
        r"C:\Work Area\App - Copy\main.ts",
        r#""C:\Work Area\App - Copy""#,
        r"“C:\Work Area\App — Copy\main.ts”",
        "/work/web — archive/src",
        "/work/web - copy/src",
    ] {
        assert!(
            attribute_title(title, &projects).is_none(),
            "synthetic sibling"
        );
    }
    for title in [
        r#""C:\Work Area\App""#,
        r"[C:\Work Area\App]",
        r"(C:\Work Area\App)",
        "C:/Work Area/App — Terminal",
        "C:/Work Area/App - editor",
        r#""C:\Work Area\App" - editor"#,
        "C:/Work Area/App/",
        "C:/Work Area/App  ",
    ] {
        assert_eq!(
            attribute_title(title, &projects).map(|p| p.project_id.as_str()),
            Some("desktop")
        );
    }
    assert_eq!(
        attribute_title("/work/web archive/src — 메모", &projects).map(|p| p.project_id.as_str()),
        Some("memo")
    );
}

#[test]
fn a_name_inside_a_foreign_path_or_url_is_not_a_label() {
    let projects = profiles();
    for title in [
        r"C:\elsewhere\Old App — Terminal",
        "/tmp/어제 메모",
        "https://example.test/?project=go",
        "https://example.test/?next=/work/web",
        "https://example.test/?next=C:/Work Area/App",
    ] {
        assert!(
            attribute_title(title, &projects).is_none(),
            "false positive for synthetic URL or path"
        );
    }
    let title = "/tmp/어제 메모 — devbox — 편집기";
    assert_eq!(
        attribute_title(title, &projects).map(|p| p.project_id.as_str()),
        Some("devbox")
    );
}

#[test]
fn respect_drive_and_distribution_boundaries() {
    let projects = profiles();
    for path in [
        r"\\wsl.localhost\Ubuntu\work\south\api\main.rs",
        r"\\wsl$\Ubuntu\work\south\api",
    ] {
        assert_eq!(
            attribute_title(path, &projects).map(|p| p.project_id.as_str()),
            Some("south")
        );
    }
    for path in [
        r"\\wsl$\Unused\work\south\api",
        "https://elsewhere/work/web",
        "/work/web/../sibling",
        "c:/work area/app2",
        "D:/work/감마선",
    ] {
        assert!(attribute_title(path, &projects).is_none());
    }
}

#[test]
fn do_not_infer_a_project_from_a_mask_or_a_partial_word() {
    let projects = [ProjectMatch::named("private", &["redacted", "go", "분석"])];
    for title in [
        "[redacted] — editor",
        "go[redacted]",
        "go\u{301}",
        "어제분석",
        "archive/go",
        "go.zip",
    ] {
        assert!(
            attribute_title(title, &projects).is_none(),
            "unexpected match"
        );
    }
}

#[test]
fn ambiguous_matches_conserve_duration_without_favoring_registration_order() {
    let (attributed, other) = super::attribute_sessions(
        &[
            ("code".into(), "backend".into(), 1000),
            ("code".into(), "api · 작업".into(), 2000),
            ("code".into(), "개요 — /work/north/api".into(), 4000),
        ],
        &profiles(),
    );
    assert_eq!((other.sessions, other.duration_ms), (2, 3000));
    assert_eq!(attributed.len(), 1);
    assert_eq!(attributed[0].project_id, "north");
    assert_eq!(attributed[0].duration_ms, 4000);
}

fn labels() -> Vec<(String, Option<&'static str>)> {
    let mut rows = [
        ("go — main", Some("go")),
        ("WEB — index", Some("web")),
        ("devbox - src", Some("devbox")),
        ("devbox-api | main", Some("child")),
        ("메모 — 오늘", Some("memo")),
        ("Google Chrome", None),
        ("Webinar", None),
        ("Django", None),
        ("api | main", None),
        ("API — debug", None),
        ("Music", None),
        ("Calendar", None),
    ]
    .into_iter()
    .map(|(title, id)| (title.into(), id))
    .collect::<Vec<_>>();

    // 48 labels from title forms in editors, consoles and browser tabs.
    for (id, name) in [
        ("go", "Go"),
        ("web", "WEB"),
        ("devbox", "devBOX"),
        ("child", "devbox-api"),
        ("memo", "메모"),
        ("desktop", "app"),
        ("gamma", "감마"),
        ("search", "lib.rs"),
    ] {
        for title in [
            format!("{name} — 개요"),
            format!("main.ts - {name} - Visual Studio Code"),
            format!("[{name}] 편집 중"),
            format!("터미널 (WSL) · {name}"),
            format!("변경사항 | {name} | Git"),
            format!("‘{name}’ 작업 · 브라우저"),
        ] {
            rows.push((title, Some(id)));
        }
    }

    // 40 explicit roots. When paths are nested the most specific one wins.
    for (id, path, _) in PROFILES {
        for title in [
            format!("{path}/src/main.rs"),
            format!("Terminal [{path}]"),
            format!("\"{path}/src/index.ts\" — 편집기"),
            format!("작업 중 — {path}/ — Terminal"),
        ] {
            rows.push((title, Some(*id)));
        }
    }

    // 30 explicit user aliases, including spaces and punctuation.
    for (id, _, names) in PROFILES {
        let alias = names[1];
        for title in [
            format!("{alias} (검토)"),
            format!("{} | 문서", alias.to_uppercase()),
            format!("저장됨 · [{alias}] — IDE"),
        ] {
            rows.push((title, Some(*id)));
        }
    }

    // 16 paths on mounted Windows drives, inconsistent case, and conflicting short names.
    for (id, path) in [
        ("desktop", r"C:\Work Area\App"),
        ("gamma", r"D:\work\감마"),
        ("desktop", "c:/work area/app"),
        ("gamma", "d:/WORK/감마"),
    ] {
        for title in [
            path.to_owned(),
            format!(r"{path}\lib\index.ts"),
            format!("메모 · {path} — VS Code"),
            format!("파일 [{path}]"),
        ] {
            rows.push((title, Some(id)));
        }
    }

    // 54 hard negatives: subwords, similar roots, unrelated URLs and ambiguous projects.
    for title in [
        "Golang",
        "Django project",
        "lego",
        "go2",
        "GoLand",
        "go_test",
        "websocket",
        "MyWeb",
        "web-server",
        "web2",
        "Chrome Webstore",
        "http://web.test",
        "devbox2",
        "my-devbox",
        "Devbox.local",
        "devbox-api-dev",
        "devbox_api",
        "devbox-apix",
        "메모장",
        "할일메모",
        "감마선",
        "베타감마",
        "메모_오늘",
        "오늘의 프런트엔드",
        "application",
        "Apple",
        "app.exe",
        "desk.client2",
        "mylib.rs",
        "lib.rs.old",
        "API",
        "main.rs — api",
        "Backend",
        "BACKEND | 문서",
        "backend — running",
        "api [WSL]",
        "go | web",
        "메모 + devbox",
        "감마 • go",
        "app — payment-core",
        "devbox-api · devbox",
        "주문 처리 (web)",
        "/work/north/api2",
        "/foo/work/web",
        "/work/web-old",
        "/work/DEVBOX",
        "https://example.test/work/devbox",
        "/unregistered/go",
        "new/path/web/index",
        "/work/north/api | /work/south/api",
        "C:\\Other\\App",
        "C:\\Work Area\\Application",
        "공유 폴더함",
        "쿼리 도구들",
    ] {
        rows.push((title.into(), None));
    }
    rows
}

#[test]
fn quality_of_attribution_on_labeled_window_titles() {
    let labels = labels();
    assert_eq!(labels.len(), 200);
    assert_eq!(
        labels
            .iter()
            .map(|row| &row.0)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        200
    );
    let mut profiles = profiles();
    let known = Machine {
        host: Some("workbox".into()),
        home: Some("/home/operator".into()),
        distro: Some("Ubuntu".into()),
    };
    for machine in [Machine::unknown(), known] {
        for _ in 0..2 {
            let matcher = Matcher::new(&profiles, &machine);
            let (mut correct, mut positive, mut assigned, mut expected, mut review) =
                (0, 0, 0, 0, 0);
            for (i, (title, wanted)) in labels.iter().enumerate() {
                let got = matcher.find(title).map(|p| p.project_id.as_str());
                correct += usize::from(got == *wanted);
                review += usize::from(i < 12 && got == *wanted);
                expected += usize::from(wanted.is_some());
                assigned += usize::from(got.is_some());
                positive += usize::from(got.is_some() && got == *wanted);
                if got != *wanted {
                    eprintln!("synthetic mismatch #{i} expected {wanted:?}, got {got:?}");
                }
            }
            println!(
                "matched {correct}/200, review {review}/12, precision {positive}/{assigned}, recall {positive}/{expected}"
            );
            assert_eq!(review, 12);
            assert!(
                correct == 200
                    && positive * 100 >= 95 * assigned
                    && positive * 100 >= 95 * expected
            );
            profiles.reverse();
        }
    }
}

#[path = "set_tests.rs"]
mod set_tests;
