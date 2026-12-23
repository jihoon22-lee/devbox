//! The folder of the program in front of a terminal, asked of Linux the way tmux asks
//! (`osdep_get_cwd`): tmux 3.4 and 3.5 rewrite the folder names they print.
use std::path::{Path, PathBuf};

/// The folder of the program in the foreground of the terminal that process `pane` was started on,
/// or `None` when Linux does not tell, or tells it only for another mount namespace.
pub(crate) fn folder(pane: u32) -> Option<PathBuf> {
    folder_in(Path::new("/proc"), pane)
}

fn folder_in(proc: &Path, pane: u32) -> Option<PathBuf> {
    // A program chooses its name, so it need not be UTF-8 and may hold spaces and brackets.
    let stat = std::fs::read(proc.join(pane.to_string()).join("stat")).ok()?;
    let end = stat.iter().rposition(|byte| *byte == b')')?;
    let mut fields = std::str::from_utf8(&stat[end + 1..])
        .ok()?
        .split_ascii_whitespace();
    // After the name: state, parent, group, session, terminal, foreground group.
    let session: u32 = fields.nth(3)?.parse().ok()?;
    let group: u32 = fields.nth(1)?.parse().ok().filter(|group| *group > 0)?;
    let own = std::fs::read_link(proc.join("self/ns/mnt")).ok()?;
    // A path from another mount namespace can name another folder here.
    // Read links only, for every listed shell: a `stat` of the folder could hang on a remote drive.
    let cwd = |pid: u32| {
        let dir = proc.join(pid.to_string());
        let shared = std::fs::read_link(dir.join("ns/mnt")).ok()? == own;
        shared
            .then(|| std::fs::read_link(dir.join("cwd")).ok())
            .flatten()
    };
    cwd(group).or_else(|| cwd(session))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// The mount namespace this code runs in, in a made-up `/proc`.
    fn fake_proc() -> tempfile::TempDir {
        let proc = tempfile::tempdir().expect("fixture proc");
        std::fs::create_dir_all(proc.path().join("self/ns")).expect("fixture self");
        symlink("mnt:[1]", proc.path().join("self/ns/mnt")).expect("fixture namespace");
        proc
    }

    fn move_to_another_namespace(proc: &Path, pid: u32) {
        let link = proc.join(pid.to_string()).join("ns/mnt");
        std::fs::remove_file(&link).expect("fixture namespace");
        symlink("mnt:[2]", link).expect("fixture namespace");
    }

    /// A made-up `/proc` entry; `stat` carries only the fields up to the foreground group.
    fn process(proc: &Path, pid: u32, name: &str, session: u32, tpgid: i32, cwd: Option<&str>) {
        let dir = proc.join(pid.to_string());
        std::fs::create_dir_all(dir.join("ns")).expect("fixture process");
        symlink("mnt:[1]", dir.join("ns/mnt")).expect("fixture namespace");
        let stat = format!("{pid} ({name}) S 1 {pid} {session} 34816 {tpgid} 4194304\n");
        std::fs::write(dir.join("stat"), stat).expect("fixture stat");
        if let Some(cwd) = cwd {
            symlink(cwd, dir.join("cwd")).expect("fixture cwd");
        }
    }

    #[test]
    fn a_program_name_with_brackets_and_spaces_does_not_shift_the_fields() {
        let proc = fake_proc();
        process(
            proc.path(),
            10,
            "a) S 1 2 3 4 5 (b) ",
            10,
            20,
            Some("/shell"),
        );
        process(proc.path(), 20, "front", 10, 20, Some("/front"));
        assert_eq!(folder_in(proc.path(), 10), Some("/front".into()));
    }

    #[test]
    fn a_group_that_does_not_tell_its_folder_falls_back_to_the_session() {
        let proc = fake_proc();
        // The pane process is not the session leader, so the answer can only be the session's.
        process(proc.path(), 10, "bash", 5, 20, Some("/pane"));
        process(proc.path(), 5, "bash", 5, 20, Some("/session"));
        process(proc.path(), 20, "sudo", 5, 20, None);
        // Linux shows neither link of another user's process.
        std::fs::remove_file(proc.path().join("20/ns/mnt")).expect("fixture namespace");
        assert_eq!(folder_in(proc.path(), 10), Some("/session".into()));
    }

    #[test]
    fn a_program_in_another_mount_namespace_does_not_tell_its_folder() {
        let proc = fake_proc();
        process(proc.path(), 10, "bash", 10, 20, Some("/session"));
        process(proc.path(), 20, "bwrap", 10, 20, Some("/inside"));
        move_to_another_namespace(proc.path(), 20);
        assert_eq!(folder_in(proc.path(), 10), Some("/session".into()));
    }

    #[test]
    fn a_shell_in_another_mount_namespace_has_no_folder() {
        let proc = fake_proc();
        process(proc.path(), 10, "bash", 10, 20, Some("/session"));
        process(proc.path(), 20, "front", 10, 20, Some("/front"));
        move_to_another_namespace(proc.path(), 10);
        move_to_another_namespace(proc.path(), 20);
        assert_eq!(folder_in(proc.path(), 10), None);
    }

    #[test]
    fn a_terminal_without_a_foreground_group_has_no_folder() {
        let proc = fake_proc();
        process(proc.path(), 10, "bash", 10, -1, Some("/shell"));
        process(proc.path(), 11, "bash", 11, 0, Some("/shell"));
        assert_eq!(folder_in(proc.path(), 10), None);
        assert_eq!(folder_in(proc.path(), 11), None);
    }

    #[test]
    fn a_process_that_does_not_exist_has_no_folder() {
        let proc = fake_proc();
        assert_eq!(folder_in(proc.path(), 10), None);
    }
}
