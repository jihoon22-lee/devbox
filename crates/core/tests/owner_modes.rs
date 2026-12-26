use devbox_core::{Db, Env, IndexDb, Instance, Migration, Paths};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;
use std::process::Command;

struct Home(tempfile::TempDir);

impl Env for Home {
    fn var(&self, key: &str) -> Option<String> {
        (key == "HOME").then(|| self.0.path().display().to_string())
    }
    fn uid(&self) -> u32 {
        self.0.path().metadata().expect("home").uid()
    }
}

fn paths() -> (Home, Paths) {
    let home = Home(tempfile::tempdir().expect("home"));
    let id = home.0.path().metadata().expect("home").ino();
    let instance = Instance::parse(&format!("test-{id}")).expect("test");
    let paths = Paths::resolve(instance, &home).expect("paths");
    (home, paths)
}

fn mode(path: &Path) -> u32 {
    path.metadata().expect("mode").mode() & 0o777
}

fn set(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("set mode");
}

#[test]
fn creation_is_private_under_each_umask() -> Result<(), Box<dyn std::error::Error>> {
    // umask belongs to the process. Keep the other test threads out of it.
    if std::env::var_os("DEVBOX_TEST_CHILD_MASK").is_none() {
        for mask in ["000", "002", "022", "077"] {
            let child = Command::new("sh")
                .args(["-c", "umask \"$DEVBOX_TEST_CHILD_MASK\" && exec \"$0\" --exact creation_is_private_under_each_umask"])
                .arg(std::env::current_exe()?)
                .env("DEVBOX_TEST_CHILD_MASK", mask)
                .status()?;
            assert!(child.success(), "umask {mask}");
        }
        return Ok(());
    }
    let (_home, p) = paths();
    p.ensure_dirs()?;
    let _index = IndexDb::open(&p.index_db_path)?;
    drop(Db::open(&p.db_path, &p.backups_dir, "1", &[])?);
    let m = Migration {
        domain: "t",
        version: 1,
        sql: "CREATE TABLE t (v);",
    };
    let _db = Db::open(&p.db_path, &p.backups_dir, "2", &[m])?;
    for dir in [&p.data_dir, &p.state_dir, &p.log_dir, &p.backups_dir] {
        assert_eq!(mode(dir), 0o700);
    }
    for name in ["devbox.db", "index.db"] {
        for suffix in ["", "-wal", "-shm"] {
            assert_eq!(mode(&p.data_dir.join(format!("{name}{suffix}"))), 0o600);
        }
    }
    for name in ["devbox-pre-2.db", ".devbox-backup"] {
        assert_eq!(mode(&p.backups_dir.join(name)), 0o600);
    }
    Ok(())
}

#[test]
fn existing_installation_changes_only_the_private_modes() -> Result<(), Box<dyn std::error::Error>>
{
    let (_home, p) = paths();
    p.ensure_dirs()?;
    let dirs = [&p.data_dir, &p.state_dir, &p.log_dir, &p.backups_dir];
    for dir in dirs {
        set(dir, 0o775);
    }
    set(&p.instance_config_dir, 0o775);
    let foreign = p.backups_dir.join("devbox-pre-unowned.db");
    fs::write(&foreign, "unrelated")?;
    set(&foreign, 0o664);
    let receipt = p.backups_dir.join(".devbox-backup");
    fs::write(&receipt, r#"{"name":"devbox-pre-1.db","batch":[]}"#)?;
    set(&receipt, 0o644);
    let files = [
        "devbox.db",
        "index.db",
        "devbox.db-wal",
        "index.db-shm",
        "backups/devbox-pre-1.db",
    ]
    .map(|s| p.data_dir.join(s));
    for file in &files {
        fs::write(file, "old")?;
        set(file, 0o644);
    }
    let before = p.db_path.metadata()?.modified()?;
    p.ensure_dirs()?;
    assert_eq!(mode(&p.instance_config_dir), 0o775);
    assert_eq!(mode(&foreign), 0o664);
    for dir in dirs {
        assert_eq!(mode(dir), 0o700);
    }
    assert_eq!(mode(&receipt), 0o600);
    for file in files {
        assert_eq!(mode(&file), 0o600);
        assert_eq!(fs::read(file).expect("unchanged"), b"old");
    }
    assert_eq!(p.db_path.metadata()?.modified()?, before);
    Ok(())
}

#[test]
fn linked_folders_and_files_are_left_alone() -> Result<(), Box<dyn std::error::Error>> {
    let (home, p) = paths();
    let outside = home.0.path().join("elsewhere");
    fs::create_dir_all(outside.join("backups"))?;
    fs::create_dir_all(p.data_dir.parent().expect("parent"))?;
    symlink(&outside, &p.data_dir)?;
    fs::write(outside.join("devbox.db"), "outside")?;
    set(&outside, 0o755);
    set(&outside.join("backups"), 0o775);
    set(&p.db_path, 0o644);
    p.ensure_dirs()?;
    assert_eq!(mode(&outside), 0o755);
    assert_eq!(mode(&p.backups_dir), 0o775);
    assert_eq!(mode(&p.db_path), 0o644);
    fs::remove_file(&p.data_dir)?;
    fs::create_dir(&p.data_dir)?;
    symlink(outside.join("devbox.db"), &p.db_path)?;
    p.ensure_dirs()?;
    assert_eq!(mode(&p.db_path), 0o644);
    Ok(())
}

#[test]
fn shared_config_and_hard_link_keep_their_modes() -> Result<(), Box<dyn std::error::Error>> {
    let (home, mut p) = paths();
    p.instance_config_dir = p.data_dir.clone();
    fs::create_dir_all(&p.data_dir)?;
    set(&p.data_dir, 0o775);
    fs::write(&p.db_path, "linked")?;
    fs::hard_link(&p.db_path, home.0.path().join("second"))?;
    set(&p.db_path, 0o644);
    p.ensure_dirs()?;
    assert_eq!((mode(&p.data_dir), mode(&p.db_path)), (0o775, 0o644));
    Ok(())
}
