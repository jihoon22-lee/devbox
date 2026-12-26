//! The processes of a task from made up `/proc` and cgroup trees.

use super::{
    model::{ChatProcess, ChatRecord},
    procs::*,
};
use crate::{state::AgentEvent, tool_lifecycle::Phase};
use devbox_harness::{
    adapter::{self, Family, Helper},
    client::own_uid,
};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

const TASK: &str = "a0123456789abcdef0123456789abcdef";
const HOST: &str =
    "devbox --instance test-a agent-host --task a0123456789abcdef0123456789abcdef --generation 1";
const PREPARES: &str = "bash -c exec 2>&1\n( set -e\n  npm ci\n)\n";

struct Tree(tempfile::TempDir);

impl Tree {
    fn new() -> Self {
        let tree = Self(tempfile::tempdir().expect("owned trees"));
        fs::create_dir_all(tree.scope()).expect("scope");
        fs::create_dir(tree.proc()).expect("proc");
        // What else is in `/proc`.
        fs::create_dir(tree.proc().join("sys")).expect("proc");
        fs::write(tree.proc().join("uptime"), "1 1").expect("proc");
        tree
    }
    fn proc(&self) -> PathBuf {
        self.0.path().join("proc")
    }
    fn scope(&self) -> PathBuf {
        self.0.path().join("cgroup/one.scope")
    }
    /// A process that started at a hundred times its number.
    fn process(&self, pid: i32, ppid: i32, name: &str, command: &str) {
        self.process_in(pid, ppid, name, command, 'S');
    }
    fn process_in(&self, pid: i32, ppid: i32, name: &str, command: &str, state: char) {
        let folder = self.proc().join(pid.to_string());
        fs::create_dir_all(&folder).expect("process");
        let rest = "0 ".repeat(17);
        let stat = format!("{pid} ({name}) {state} {ppid} {rest}{} 0 0\n", pid * 100);
        fs::write(folder.join("stat"), stat).expect("stat");
        let words = command.replace(' ', "\0") + "\0";
        fs::write(folder.join("cmdline"), words).expect("cmdline");
        fs::write(folder.join("cgroup"), "0::/one\n").expect("cgroup");
    }
    fn environ(&self, pid: i32, variables: &[&str]) {
        let path = self.proc().join(pid.to_string()).join("environ");
        fs::write(path, variables.join("\0") + "\0").expect("environ");
    }
    fn holds(&self, folder: &str, pids: &[i32]) {
        let folder = self.scope().join(folder);
        fs::create_dir_all(&folder).expect("cgroup");
        let lines: String = pids.iter().map(|pid| format!("{pid}\n")).collect();
        fs::write(folder.join("cgroup.procs"), lines).expect("cgroup.procs");
    }
    fn read(&self) -> Vec<Proc> {
        of_scopes(&self.proc(), &[self.scope()]).expect("read")
    }
}

fn pids(procs: &[Proc]) -> Vec<i32> {
    procs.iter().map(|proc| proc.pid).collect()
}

fn own(helpers: &[Helper]) -> Own<'_> {
    Own {
        instance: "test-a",
        task: TASK,
        tool: Some((20, 2000)),
        baseline: &[],
        helpers,
    }
}

fn left(procs: &[Proc], own: &Own<'_>) -> Vec<i32> {
    work(procs, own).iter().map(|proc| proc.pid).collect()
}

/// A host with its tool.
fn hosted() -> Tree {
    let tree = Tree::new();
    tree.process(10, 1, "devbox", HOST);
    tree.process(20, 10, "tool", "tool app-server");
    tree
}

#[test]
fn a_scope_is_read_with_what_is_below_it() {
    let tree = hosted();
    tree.process(31, 1, "node (dev) S 1", "node server.js --port 3000");
    tree.process_in(32, 20, "gone", "", 'Z');
    tree.process(33, 20, "kworker", "");
    tree.holds("", &[33, 10, 20]);
    tree.holds("inner", &[]);
    // A second time while it moves, one that ended, and one that is gone by now.
    tree.holds("inner/deeper", &[31, 20, 32, 34]);
    let procs = tree.read();
    assert_eq!(pids(&procs), [10, 20, 31, 33]);
    assert_eq!(
        (procs[2].ppid, procs[2].started, procs[2].name.as_str()),
        (1, 3100, "node (dev) S 1")
    );
    assert_eq!(procs[2].command, "node server.js --port 3000");
    assert_eq!(procs[3].command, "kworker", "without a command line");
}

#[test]
fn what_cannot_be_read_is_an_error() {
    let tree = hosted();
    let read = || of_scopes(&tree.proc(), &[tree.scope()]);
    assert!(read().is_err(), "no list of processes");
    // The kernel's word for a process that cannot be seen from here.
    tree.holds("", &[10, 0]);
    assert!(read().is_err(), "a process without a number");
    tree.holds("", &[10]);
    assert!(read().is_ok());
    let stat = tree.proc().join("10/stat");
    fs::remove_file(&stat).expect("stat");
    fs::create_dir(&stat).expect("stat");
    assert!(read().is_err(), "a process that is there and not read");
    let other = tree.0.path().join("cgroup/other.scope");
    assert!(of_scopes(&tree.proc(), &[other]).is_err(), "no such scope");
}

#[test]
fn without_a_scope_both_variables_name_the_task() {
    let tree = Tree::new();
    let id = format!("DEVBOX_AGENT_ID={TASK}");
    for (pid, variables) in [
        (10, vec!["A=1", id.as_str(), "DEVBOX_INSTANCE=test-a"]),
        (11, vec![id.as_str(), "DEVBOX_INSTANCE=prod"]),
        (12, vec![id.as_str(), "DEVBOX_INSTANCE=test-ab"]),
        (13, vec![id.as_str()]),
        (14, vec!["DEVBOX_INSTANCE=test-a"]),
        (15, vec!["DEVBOX_AGENT_ID=a01", "DEVBOX_INSTANCE=test-a"]),
        (16, vec!["XDEVBOX_INSTANCE=test-a", id.as_str()]),
        (17, vec![id.as_str(), "DEVBOX_INSTANCE=test-a"]),
    ] {
        tree.process(pid, 1, "sleep", "sleep 300");
        tree.environ(pid, &variables);
    }
    let longer = format!("{id}0");
    tree.process(18, 1, "sleep", "sleep 300");
    tree.environ(18, &[&longer, "DEVBOX_INSTANCE=test-a"]);
    // One that ended meanwhile.
    fs::create_dir(tree.proc().join("20")).expect("process");
    let read = || of_task(&tree.proc(), "test-a", TASK, own_uid());
    assert_eq!(pids(&read().expect("read").procs), [10, 17]);
    fs::create_dir(tree.proc().join("20/environ")).expect("environ");
    assert!(read().is_err(), "neither gone nor another user's");
    assert!(of_task(Path::new("/nowhere"), "test-a", TASK, own_uid()).is_err());
}

#[test]
fn a_process_that_hides_its_environment_is_not_known() {
    let tree = Tree::new();
    let closed = |pid| {
        tree.process(pid, 1, "ssh-agent", "ssh-agent");
        tree.environ(pid, &["A=1"]);
        let environ = tree.proc().join(pid.to_string()).join("environ");
        fs::set_permissions(environ, fs::Permissions::from_mode(0o000)).expect("mode");
    };
    let read = |user| {
        let read = of_task(&tree.proc(), "test-a", TASK, user).expect("read");
        (pids(&read.procs), read.hidden)
    };
    // Nothing of the task was found, and the session of the user is older than all of it.
    closed(9);
    assert_eq!(read(own_uid()), (vec![], false));
    let id = format!("DEVBOX_AGENT_ID={TASK}");
    tree.process(10, 1, "sleep", "sleep 300");
    tree.environ(10, &[&id, "DEVBOX_INSTANCE=test-a"]);
    assert_eq!(read(own_uid()), (vec![10], false));
    // One in a container, and one that is about to end.
    closed(11);
    let file = |pid: i32, name| tree.proc().join(pid.to_string()).join(name);
    fs::write(file(11, "cgroup"), "0::/other\n").expect("cgroup");
    closed(12);
    let stat = fs::read_to_string(file(12, "stat")).expect("stat");
    let ending = stat.replacen("S 1 0 0 0 0 0 ", "R 1 0 0 0 0 4194308 ", 1);
    assert_ne!(stat, ending);
    fs::write(file(12, "stat"), ending).expect("stat");
    assert_eq!(read(own_uid()), (vec![10], false));
    closed(13);
    assert_eq!(read(own_uid()), (vec![10], true));
    assert_eq!(read(own_uid() + 1), (vec![10], false), "another user's");
}

#[test]
fn the_host_its_shells_and_the_tool_are_not_work() {
    let tree = hosted();
    tree.process(21, 10, "bash", PREPARES);
    // The shell of the brackets around the lines, and one that a line opened itself.
    tree.process(22, 21, "bash", PREPARES);
    tree.process(23, 22, "npm", "npm ci");
    tree.process(24, 21, "sleep", "sleep 300");
    tree.process(25, 20, "bash", "bash -lc sleep 300");
    // Another task's host is not this task's.
    let other = HOST.replace("a0123", "a9123");
    tree.process(26, 20, "devbox", &other);
    tree.process(27, 26, "bash", "bash");
    tree.holds("", &[10, 20, 21, 22, 23, 24, 25, 26, 27]);
    let procs = tree.read();
    assert_eq!(left(&procs, &own(&[])), [23, 24, 25, 26, 27]);
    // The number of the tool belongs to another process by now.
    let mut reused = own(&[]);
    reused.tool = Some((25, 1));
    assert_eq!(left(&procs, &reused), [23, 24, 25, 26, 27]);
}

#[test]
fn only_what_came_after_the_first_instruction_is_work() {
    let tree = hosted();
    tree.process(30, 20, "node", "node mcp-server.js");
    tree.process(31, 30, "sleep", "sleep 300");
    tree.holds("", &[10, 20, 30, 31]);
    let procs = tree.read();
    let now: Vec<_> = procs.iter().map(Proc::id).collect();
    let left_of = |process, stored: Option<Vec<(i32, u64)>>| {
        let record = ChatRecord {
            process,
            tool_process: Some((20, 2000)),
            baseline: stored,
            ..Default::default()
        };
        let mut own = own(&[]);
        own.baseline = baseline(&record, &now);
        left(&procs, &own)
    };
    let nothing: [i32; 0] = [];
    // Before the first instruction the open tool has done nothing for the user yet.
    assert_eq!(left_of(ChatProcess::On, None), nothing);
    // While it opens, it is what the preparation started.
    assert_eq!(left_of(ChatProcess::Starting, None), [30, 31]);
    // The list could not be read: everything shows.
    assert_eq!(left_of(ChatProcess::On, Some(vec![])), [30, 31]);
    assert_eq!(left_of(ChatProcess::On, Some(vec![(30, 3000)])), [31]);
    assert_eq!(left_of(ChatProcess::Off, Some(vec![(30, 3000)])), [31]);
    // Its number was given to another process.
    assert_eq!(left_of(ChatProcess::On, Some(vec![(30, 2999)])), [30, 31]);
}

#[test]
fn a_server_that_a_package_launcher_starts_late_is_the_tools_own() {
    for launcher in [
        "npm exec @playwright/mcp@latest",
        "node /usr/local/bin/npx -y @playwright/mcp@latest",
        "/home/u/.local/bin/uvx mcp-server-git",
        "bun x some-mcp",
    ] {
        let tree = hosted();
        tree.process(30, 20, "npm exec @playw", launcher);
        // The number of a process here is also the second in which it began.
        tree.process(41, 30, "sh", "sh -c \"playwright-mcp\"");
        tree.process(42, 41, "node", "node /home/u/.npm/_npx/9/playwright-mcp");
        tree.process(43, 42, "node", "node watchdog.js");
        tree.process(60, 42, "chrome", "chrome --headless");
        // The model's own command, and one of the same words that it started.
        tree.process(61, 20, "sh", "sh -c \"npm run dev\"");
        tree.process(70, 20, "npm exec vite", "npm exec vite");
        tree.process(71, 70, "node", "node vite.js");
        tree.holds("", &[10, 20, 30, 41, 42, 43, 60, 61, 70, 71]);
        let mut own = own(&[]);
        own.baseline = &[(30, 3000)];
        assert_eq!(left(&tree.read(), &own), [60, 61, 70, 71], "{launcher}");
    }
}

#[test]
fn the_helpers_of_a_launched_server_are_its_own_for_a_moment_only() {
    let tree = hosted();
    // The launcher may itself stand below a wrapper that was there before.
    tree.process(29, 20, "node", "node wrapper.js");
    tree.process(30, 29, "npm exec mcp", "npm exec mcp");
    tree.process(41, 30, "sh", "sh -c mcp");
    tree.process(42, 41, "node", "node mcp.js");
    tree.process(44, 42, "node", "node watchdog.js");
    // Each one does not begin the time anew.
    tree.process(46, 44, "node", "node later.js");
    tree.holds("", &[10, 20, 29, 30, 41, 42, 44, 46]);
    let mut own = own(&[]);
    own.baseline = &[(29, 2900), (30, 3000)];
    assert_eq!(left(&tree.read(), &own), [46]);
}

#[test]
fn what_the_preparation_left_is_work() {
    let tree = hosted();
    tree.process(15, 1, "node", "node server.js");
    tree.process(30, 20, "node", "node mcp-server.js");
    tree.holds("", &[10, 15, 20, 30]);
    let procs = tree.read();
    let now: Vec<_> = procs.iter().map(Proc::id).collect();
    let mut record = ChatRecord {
        process: ChatProcess::On,
        tool_process: Some((20, 2000)),
        ..Default::default()
    };
    let mut own = own(&[]);
    own.baseline = baseline(&record, &now);
    assert_eq!(left(&procs, &own), [15]);
    // The clock is too coarse to tell the last of the preparation from the tool.
    let now = [(15, 1500), (19, 2000), (20, 2000), (21, 2000)];
    assert_eq!(baseline(&record, &now), [(20, 2000), (21, 2000)]);
    record.tool_process = None;
    assert!(baseline(&record, &now).is_empty(), "nobody knows its tool");
}

#[test]
fn what_the_tool_keeps_for_itself_is_not_work() {
    let helper = |name, children, work| Helper {
        name,
        children,
        work,
    };
    let tree = hosted();
    tree.process(30, 20, "tool-pty", "tool-pty");
    tree.process(31, 30, "bash", "bash");
    tree.process(32, 31, "sleep", "sleep 1");
    tree.process(40, 1, "tool-hub", "tool-hub");
    tree.process(41, 40, "node", "node mcp.js");
    tree.process(42, 41, "sleep", "sleep 2");
    tree.process(43, 40, "runner", "runner npm run dev");
    tree.process(44, 43, "tool-hub", "a server of the user");
    tree.process(45, 44, "sleep", "sleep 3");
    // The beginning of a name is not the name.
    tree.process(50, 20, "tool-hub-dev", "tool-hub-dev");
    tree.process(60, 20, "runner", "runner alone");
    let all = [10, 20, 30, 31, 32, 40, 41, 42, 43, 44, 45, 50, 60];
    tree.holds("", &all);
    let procs = tree.read();
    let pty = helper("tool-pty", false, None);
    let hub = helper("tool-hub", true, None);
    assert_eq!(left(&procs, &own(&[pty, hub])), [31, 32, 50, 60]);
    let hub = helper("tool-hub", true, Some("runner"));
    let named = left(&procs, &own(&[pty, hub]));
    assert_eq!(named, [31, 32, 43, 44, 45, 50, 60]);
    // A recognized service may belong to another conversation.
    let helpers = [pty, hub];
    let mut own = own(&helpers);
    own.baseline = &[(43, 4300)];
    assert_eq!(left(&procs, &own), [31, 32, 43, 44, 45, 50, 60]);
}

#[test]
fn processes_that_name_each_other_are_work() {
    let tree = hosted();
    tree.process(30, 31, "a", "a");
    tree.process(31, 30, "b", "b");
    tree.holds("", &[10, 20, 30, 31]);
    assert_eq!(left(&tree.read(), &own(&[])), [30, 31]);
}

#[test]
fn a_command_line_is_shown_without_its_token_and_with_what_hides() {
    assert_eq!(line("printf \u{1b}[2J"), "printf \\u{1b}[2J");
    let token = format!("ghp_{}", "a1B2".repeat(9));
    let shown = line(&format!("curl -H {token} x"));
    assert!(!shown.contains("ghp_a1B2") && shown.starts_with("curl -H "));
    assert_eq!(line(&"가".repeat(300)), "가".repeat(200));
}

#[test]
fn review_shared_services_are_work_even_before_the_first_prompt() {
    let tree = hosted();
    tree.process(30, 20, "omp daemon", "omp daemon");
    tree.process(31, 30, "omp", "omp service");
    tree.process(32, 31, "node", "node server.js");
    tree.process(33, 32, "sleep", "sleep 10");
    tree.holds("", &[10, 20, 30, 31, 32, 33]);
    let procs = tree.read();
    let now: Vec<_> = procs.iter().map(Proc::id).collect();
    let helpers = devbox_harness::adapter::tool(devbox_harness::adapter::Family::Omp).helpers();
    for stored in [None, Some(now.clone())] {
        let record = ChatRecord {
            process: ChatProcess::On,
            tool_process: Some((20, 2000)),
            baseline: stored,
            ..Default::default()
        };
        let mut own = own(helpers);
        own.baseline = baseline(&record, &now);
        assert_eq!(left(&procs, &own), [31, 32, 33]);
    }
}

#[test]
fn only_the_process_says_that_the_terminal_runs() {
    let exited = Phase::Ended(AgentEvent::Exited { code: 0 });
    let failed = Phase::Ended(AgentEvent::SetupFailed { code: 0 });
    let codex = ("codex", "codex");
    let listens = ("codex", "/home/a/bin/codex app-server --listen unix");
    let daemon = ("codex", "node /usr/bin/codex app-server daemon pid-up");
    let serves = ("opencode", "opencode serve --service");
    let omp = ("omp daemon", "omp daemon");
    // The phase, the tool, what is left of its terminal, and whether that counts as running.
    type Row<'a> = (&'a Phase, Family, &'a [(&'a str, &'a str)], bool);
    let table: [Row<'_>; 14] = [
        (&Phase::Tool, Family::Codex, &[codex], true),
        (&Phase::Tool, Family::Codex, &[codex, listens, daemon], true),
        (&Phase::Tool, Family::Codex, &[listens, daemon], false),
        (&Phase::Tool, Family::OpenCode, &[serves], false),
        (&Phase::Tool, Family::Omp, &[omp], false),
        (&Phase::Tool, Family::Codex, &[], false),
        // What a conversation is held with.
        (
            &Phase::Tool,
            Family::Codex,
            &[("codex", "codex app-server")],
            true,
        ),
        (
            &Phase::Tool,
            Family::Codex,
            &[("codex", "codex app-server --listen stdio")],
            true,
        ),
        (
            &Phase::Tool,
            Family::OpenCode,
            &[("opencode", "opencode serve")],
            true,
        ),
        // Its words alone are not the tool's server.
        (
            &Phase::Tool,
            Family::Codex,
            &[("sh", "sh -c codex app-server daemon")],
            true,
        ),
        // Words the tool has printed are nobody's sign: they came from a program that is there.
        (
            &Phase::Tool,
            Family::Claude,
            &[("claude", "claude 끝났습니다")],
            true,
        ),
        (&exited, Family::Claude, &[("sleep", "sleep 60")], false),
        (&failed, Family::Claude, &[("sleep", "sleep 60")], true),
        (
            &Phase::Starting,
            Family::Claude,
            &[("bash", "bash start.sh")],
            true,
        ),
    ];
    for (phase, family, left, runs) in table {
        let tree = Tree::new();
        let pids: Vec<i32> = (10..).take(left.len()).collect();
        for (pid, (name, command)) in pids.iter().zip(left) {
            tree.process(*pid, 1, name, command);
        }
        tree.holds("", &pids);
        let procs = tree.read();
        let helpers = adapter::tool(family).helpers();
        let answer = terminal_runs(Some(phase), Some(&procs), helpers);
        assert_eq!(answer, runs, "{phase:?} {left:?}");
    }
    assert!(terminal_runs(Some(&Phase::Tool), None, &[]), "not read");
    assert!(terminal_runs(None, None, &[]));
    assert!(!terminal_runs(None, Some(&[]), &[]), "nothing is there");
    assert!(
        !terminal_runs(Some(&exited), None, &[]),
        "it said so itself"
    );
}
