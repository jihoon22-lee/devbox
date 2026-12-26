use super::Machine;
use crate::model::attribution::{Matcher, ProjectMatch};

fn here() -> Machine {
    Machine {
        host: Some("workbox".into()),
        home: Some("/home/operator".into()),
        distro: Some("Ubuntu".into()),
    }
}

fn matches(title: &str, machine: &Machine) -> bool {
    let profiles = [
        ProjectMatch::folder("x".into(), "/opt/x".into(), Some("Ubuntu"), vec![]).expect("fixture"),
    ];
    Matcher::new(&profiles, machine).find(title).is_some()
}

#[test]
fn a_prompt_of_this_machine_is_the_path_it_shows() {
    for (i, title) in [
        "operator@workbox:/opt/x",
        "operator@workbox: /opt/x",
        "operator@WORKBOX /opt/x",
        "operator@workbox.lan.:/opt/x",
        "root@workbox:/opt/x/src",
        "(venv) operator@workbox:/opt/x",
        "main:0:operator@workbox:/opt/x",
        "사용자@workbox:/opt/x",
    ]
    .iter()
    .enumerate()
    {
        assert!(matches(title, &here()), "case {i}");
    }
    let fqdn = Machine {
        host: Some("WORKBOX.lan.".into()),
        ..here()
    };
    assert!(matches("user@workbox:/opt/x", &fqdn));
    assert!(!matches("user@workbox.other: /opt/x", &fqdn));
}

#[test]
fn a_home_prompt_opens_only_for_the_user_of_this_home() {
    let profiles = [
        ProjectMatch::folder("home".into(), "/home/operator".into(), None, vec![]).expect("home"),
        ProjectMatch::folder("x".into(), "/home/operator/work/x".into(), None, vec![])
            .expect("project"),
    ];
    let machine = here();
    let matcher = Matcher::new(&profiles, &machine);
    for (title, wanted) in [
        ("operator@workbox:~", Some("home")),
        ("operator@workbox: ~/work/x", Some("x")),
        ("guest@workbox:~/work/x", None),
        ("operator@workbox:~guest/work/x", None),
    ] {
        assert!(matcher.find(title).map(|p| p.project_id.as_str()) == wanted);
    }
}

#[test]
fn another_machine_hides_the_whole_title() {
    for host in [
        "workbox2",
        "my-workbox",
        "localhost",
        "192.0.2.7",
        "[redacted]",
        "workbox.[redacted]",
        "3f2a1b",
    ] {
        assert!(!matches(&format!("operator@{host}: /opt/x — x"), &here()));
    }
    for prefix in [
        "|", "·", "•", "—", "–", "-", "\"", "“", "'", "(", ")", "[", "]", ":",
    ] {
        assert!(!matches(
            &format!("me@workbox:/opt/x {prefix} other@away:/tmp"),
            &here()
        ));
    }
    assert!(matches("scp me@away:/opt/x user@workbox:/opt/x", &here()));
    assert!(!matches("scp me@away: /opt/x x", &here()));
}

#[test]
fn an_editor_label_names_its_machine() {
    for label in ["[SSH: workbox]", "[SSH: me@WORKBOX.lan]", "[WSL: ubuntu]"] {
        assert!(matches(&format!("x {label}"), &here()));
    }
    for label in [
        "[SSH: away]",
        "[SSH: me@away]",
        "[WSL: Other]",
        "[SSH: [redacted]]",
    ] {
        assert!(!matches(&format!("x {label}"), &here()));
    }
    assert!(matches("x [WSL: Other]", &Machine::unknown()));
}

#[test]
fn text_with_an_at_sign_is_not_a_prompt() {
    for title in [
        "me@example.org / board — x",
        "me@example.org ~ 3시 | x",
        "git@host:팀/저장소.git | x",
        "회의 @ 3시 — x",
    ] {
        assert!(matches(title, &here()));
    }
}

#[test]
fn an_unknown_machine_owns_no_prompt() {
    for title in [
        "operator@workbox: /opt/x",
        "operator@workbox:/tmp — x",
        "x [SSH: workbox]",
    ] {
        assert!(!matches(title, &Machine::default()));
    }
}

#[test]
fn a_version_before_a_path_is_not_a_machine() {
    for package in ["vite@7", "devbox@1.0.5", "next@16.0.0-rc.1"] {
        assert!(matches(&format!("{package} /opt/x"), &here()));
    }
    for address in ["operator@10.0.0.5", "operator@3com.example.com"] {
        assert!(!matches(&format!("{address} /opt/x"), &here()));
    }
}

#[test]
fn bracketed_ipv6_ssh_destinations_are_remote() {
    for (i, title) in [
        "main.rs - x [SSH: ops@[2001:db8::7]] - Visual Studio Code",
        "설정.rs - /opt/x [SSH: [2001:db8::7]] - Visual Studio Code",
    ]
    .iter()
    .enumerate()
    {
        assert!(!matches(title, &here()), "case {i}");
    }
}

const KNOWN_LIMITS: &[&str] = &[
    "devbox | kim@corp.example /team",
    "devbox - deploy@railhost:/srv 배포 방법.md - Visual Studio Code",
    "main.rs - devbox [SSH: wsl] - Visual Studio Code",
    "main.rs - devbox [SSH: localhost] - Visual Studio Code",
    "operator@workbox: ~/projects/devbox$ cargo test",
    "operator@workbox: ~/projects/devbox (main)",
    "operator@WORKBOX MINGW64 /c/work/northwind",
    "operator@workbox:/opt/northlight/cedar$ vim a.rs",
    "ssh operator@railhost — devbox",
    "railhost: /home/operator/projects/devbox",
    "ssh operator@railhost: ~/x · devbox",
];

#[test]
fn review_exceptions_match_both_complete_sets() {
    assert_eq!(OWN.len(), 33);
    assert_eq!(FOREIGN.len(), 18);
    let mut remaining: std::collections::HashSet<_> = KNOWN_LIMITS.iter().copied().collect();
    assert_eq!(remaining.len(), 11);
    let profiles = [
        ("devbox", "/home/operator/projects/devbox"),
        ("northwind", "/mnt/c/work/northwind"),
        ("cedar", "/opt/northlight/cedar"),
        ("api", "/home/operator/projects/api"),
    ]
    .map(|(id, path)| {
        ProjectMatch::folder(id.into(), path.into(), Some("Ubuntu"), vec![]).expect("fixture")
    });
    let machine = here();
    let matcher = Matcher::new(&profiles, &machine);
    for (i, &(title, expected)) in OWN.iter().chain(FOREIGN).enumerate() {
        let actual = matcher.find(title).map_or("-", |p| p.project_id.as_str());
        if actual != expected {
            assert!(remaining.remove(title), "row {}", i + 1);
        }
    }
    assert_eq!(remaining.len(), 0);
}

const OWN: &[(&str, &str)] = &[
    ("devbox@1.0.5 /home/operator/projects/devbox", "devbox"),
    (
        "> devbox@1.0.5 dev /home/operator/projects/devbox",
        "devbox",
    ),
    ("vite@7.1.2 /home/operator/projects/devbox/app", "devbox"),
    (
        "rsync -a operator@railhost:/srv/logs /home/operator/projects/devbox/logs",
        "devbox",
    ),
    (
        "scp operator@railhost:/tmp/dump.sql /opt/northlight/cedar",
        "cedar",
    ),
    (
        "scp operator@railhost:~/dump.sql /opt/northlight/cedar",
        "cedar",
    ),
    ("northwind | ssh -N deploy@railhost ~/x", "northwind"),
    ("kim@corp.example / 보드 — devbox - Linear", "devbox"),
    ("devbox 회의 kim@corp.example ~ 15:00", "devbox"),
    ("kim@corp.example ~ 오후 3시 | devbox 점검", "devbox"),
    ("devbox | kim@corp.example /team", "devbox"),
    (
        "devbox - deploy@railhost:/srv 배포 방법.md - Visual Studio Code",
        "devbox",
    ),
    (
        "fix: use git@railhost:/srv/git/x.git · devbox · Pull Request",
        "devbox",
    ),
    ("✳ deploy to ops@railhost:/srv · devbox", "devbox"),
    (
        "devbox [Dev Container: Rust] - Visual Studio Code",
        "devbox",
    ),
    (
        "devbox [Codespaces: shiny space] - Visual Studio Code",
        "devbox",
    ),
    ("main.rs - devbox [SSH: wsl] - Visual Studio Code", "devbox"),
    (
        "main.rs - devbox [SSH: localhost] - Visual Studio Code",
        "devbox",
    ),
    (
        "main.rs - devbox [WSL: Ubuntu] - Visual Studio Code",
        "devbox",
    ),
    (
        "main.rs - devbox [Tunnel: workbox] - Visual Studio Code",
        "devbox",
    ),
    ("operator@workbox:~/projects/devbox", "devbox"),
    ("operator@workbox: ~/projects/api", "api"),
    ("operator@workbox: ~/projects/devbox$ cargo test", "devbox"),
    ("operator@workbox: ~/projects/devbox (main)", "devbox"),
    ("operator@WORKBOX MINGW64 /c/work/northwind", "northwind"),
    ("operator@workbox:/opt/northlight/cedar$ vim a.rs", "cedar"),
    ("root@workbox: ~", "-"),
    ("operator@railhost: ~/projects/devbox", "-"),
    ("ssh operator@railhost — devbox", "-"),
    ("railhost:/home/operator/projects/devbox", "-"),
    ("railhost: /home/operator/projects/devbox", "-"),
    ("operator@railhost:/opt/northlight/cedar$ make", "-"),
    (
        "operator@workbox: ~/projects/devbox · operator@workbox: ~/projects/api",
        "-",
    ),
];

const FOREIGN: &[(&str, &str)] = &[
    ("3. operator@railhost: /opt/northlight/cedar", "-"),
    ("3. operator@railhost:/opt/northlight/cedar", "-"),
    ("2: operator@railhost: /opt/northlight/cedar", "-"),
    ("Ubuntu operator@railhost: /opt/northlight/cedar", "-"),
    ("ssh operator@railhost: /opt/northlight/cedar", "-"),
    ("ssh operator@railhost /opt/northlight/cedar", "-"),
    ("● operator@railhost: /opt/northlight/cedar", "-"),
    ("● operator@railhost: ~/projects/devbox", "-"),
    ("⠋ operator@railhost: /opt/northlight/cedar", "-"),
    ("🔔 operator@railhost: /opt/northlight/cedar", "-"),
    ("(venv) operator@railhost: /opt/northlight/cedar", "-"),
    ("관리자: operator@railhost: /opt/northlight/cedar", "-"),
    (
        "Administrator operator@railhost: /opt/northlight/cedar",
        "-",
    ),
    ("0:bash* operator@railhost: /opt/northlight/cedar", "-"),
    ("* operator@railhost: /opt/northlight/cedar", "-"),
    ("[mosh] operator@railhost: /opt/northlight/cedar", "-"),
    ("ssh operator@railhost: ~/x · devbox", "-"),
    ("Select operator@railhost: /opt/northlight/cedar", "-"),
];

#[test]
fn bracketed_ipv6_prompts_keep_foreign_paths_out_of_local_projects() {
    for title in [
        "ops@[2001:db8::7]: /opt/x",
        "ops@[::1] /opt/x",
        "ops@[fe80::7%eth0]: /opt/x",
    ] {
        assert!(!matches(title, &here()));
    }
    assert!(matches(
        "scp ops@[2001:db8::7]:/tmp operator@workbox:/opt/x",
        &here()
    ));
}
