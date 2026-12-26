use crate::{schedule_digest::digest, *};
use std::collections::BTreeMap;

/// The expected value was made by another program from the written-down order of the bytes. If
/// it changes, an update undoes every confirmation.
#[test]
fn the_digest_has_fixed_bytes() {
    let schedule = ScheduleDef {
        id: "nightly".into(),
        task: "archive".into(),
        cron: "30 3 * * 1-5".into(),
        tz: Some("Asia/Seoul".into()),
        missed: MissedPolicy::RunOnce,
    };
    let texts = |list: &[&str]| -> Vec<String> { list.iter().map(|t| (*t).into()).collect() };
    let pairs = |list: &[(&str, &str)]| -> BTreeMap<String, String> {
        let pairs = list.iter();
        pairs.map(|(k, v)| ((*k).into(), (*v).into())).collect()
    };
    let database = ServiceDef {
        id: "database".into(),
        command: "exec ./serve".into(),
        cwd: Some("/home/me/data".into()),
        env: pairs(&[("TOKEN", "{{secret:DB}}"), ("MODE", "backup")]),
        target: RunTarget::Linux,
        depends_on: vec![],
        worktree: None,
        secrets: texts(&["DB"]),
        restart: RestartPolicy::OnFailure,
        restart_sec: 3,
        start_limit: StartLimit {
            burst: 4,
            interval_sec: 120,
        },
        ports_hint: vec![5432, 8080],
        ready_timeout_sec: 90,
    };
    let dump = TaskDef {
        id: "dump".into(),
        command: "./dump.sh > out".into(),
        cwd: Some("/home/me/data".into()),
        depends_on: texts(&["database"]),
        ..Default::default()
    };
    let archive = TaskDef {
        id: "archive".into(),
        command: "tar czf 백업.tgz out".into(),
        cwd: Some("/home/me/보관".into()),
        env: pairs(&[("LEVEL", "9")]),
        depends_on: texts(&["dump", "database"]),
        secrets: texts(&["KEY", "DB"]),
        ..Default::default()
    };
    let of = |schedule: &ScheduleDef, service: &ServiceDef, dump: &TaskDef, last: &TaskDef| {
        let steps = [
            RunDef::Service(service.clone()),
            RunDef::Task(dump.clone()),
            RunDef::Task(last.clone()),
        ];
        digest(schedule, &steps)
    };
    let fixed = of(&schedule, &database, &dump, &archive);
    assert_eq!(
        fixed,
        "78830b7fd3d5874d2ee70be73db42819d98b9d297625b938974bc2b39e95a383"
    );

    let mut seen = vec![("nothing", fixed)];
    macro_rules! changed {
        ($part:ident: $($field:ident $(.$inner:ident)? = $value:expr;)*) => {$(
            let mut other = $part.clone();
            other.$field$(.$inner)? = $value;
            assert_ne!(other, $part);
            seen.push((
                concat!(stringify!($part), ".", stringify!($field $(.$inner)?)),
                changed!(@digest $part other),
            ));
        )*};
        (@digest schedule $o:ident) => { of(&$o, &database, &dump, &archive) };
        (@digest database $o:ident) => { of(&schedule, &$o, &dump, &archive) };
        (@digest archive $o:ident) => { of(&schedule, &database, &dump, &$o) };
    }
    changed!(schedule:
        id = "weekly".into();
        task = "dump".into();
        cron = "31 3 * * 1-5".into();
        tz = None;
        missed = MissedPolicy::Skip;
    );
    changed!(database:
        id = "cache".into();
        command = "exec ./serve -v".into();
        cwd = Some("/home/me/other".into());
        env = pairs(&[("TOKEN", "{{secret:DB}}"), ("MODE", "restore")]);
        target = RunTarget::Windows;
        depends_on = texts(&["dump"]);
        worktree = Some("feature".into());
        secrets = vec![];
        restart = RestartPolicy::Always;
        restart_sec = 4;
        start_limit.burst = 5;
        start_limit.interval_sec = 121;
        ports_hint = vec![8080, 5432];
        ready_timeout_sec = 91;
    );
    changed!(archive:
        id = "pack".into();
        command = "tar czf 백업.tgz in".into();
        cwd = Some("/home/me/data".into());
        env = pairs(&[("LEVEL9", "")]);
        target = RunTarget::Windows;
        depends_on = texts(&["database", "dump"]);
        worktree = Some("feature".into());
        secrets = texts(&["DB", "KEY"]);
    );
    for (index, (field, value)) in seen.iter().enumerate() {
        assert_eq!(value.len(), 64, "{field}");
        let twin = seen[..index].iter().find(|(_, other)| other == value);
        assert_eq!(twin, None, "{field}");
    }

    // No text can move from one field into the next.
    let split = |command: &str, cwd: &str| {
        let step = RunDef::Task(TaskDef {
            command: command.into(),
            cwd: Some(cwd.into()),
            ..Default::default()
        });
        digest(&schedule, &[step])
    };
    assert_ne!(split("ab", "c"), split("a", "bc"));
}
