use super::trust::{SETTINGS, files};
use crate::adapter::{Place, TrustFiles};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use tempfile::TempDir;

/// Everything asked about in the work folder under its own name, `.env` aside.
const NAMES: [&str; 26] = [
    ".claude/.mcp.json",
    ".claude/mcp.json",
    ".codex/config.toml",
    ".lsp.json",
    ".lsp.yaml",
    ".lsp.yml",
    ".mcp.json",
    ".omp/.lsp.json",
    ".omp/.lsp.yaml",
    ".omp/.lsp.yml",
    ".omp/.mcp.json",
    ".omp/config.yml",
    ".omp/lsp.json",
    ".omp/lsp.yaml",
    ".omp/lsp.yml",
    ".omp/mcp.json",
    ".omp/plugin-overrides.json",
    ".omp/settings.json",
    ".opencode/opencode.json",
    ".opencode/opencode.jsonc",
    "lsp.json",
    "lsp.yaml",
    "lsp.yml",
    "mcp.json",
    "opencode.json",
    "opencode.jsonc",
];
/// Folders whose entries are each run.
const FOLDERS: [&str; 5] = [
    ".omp/commands",
    ".omp/extensions",
    ".omp/hooks/post",
    ".omp/hooks/pre",
    ".omp/tools",
];
/// Looked for in every folder above too.
const PLUGINS: [&str; 3] = [
    ".omp/plugins/installed_plugins.json",
    ".omp/plugins/omp-plugins.lock.json",
    ".omp/plugins/package.json",
];
const MODULES: &str = ".omp/plugins/node_modules";

fn write(root: &Path, file: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, "x").expect("file");
}

fn link(root: &Path, at: &str, to: impl AsRef<Path>) {
    let path = root.join(at);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    symlink(to, path).expect("link");
}

fn root() -> (TempDir, std::path::PathBuf) {
    let folder = tempfile::tempdir().expect("folder");
    let root = fs::canonicalize(folder.path()).expect("real path");
    (folder, root)
}

fn look(folder: &Path, home: &Path) -> io::Result<TrustFiles> {
    let var = |_: &str| -> Option<OsString> { None };
    let place = Place {
        folder,
        home,
        var: &var,
        command: "omp",
    };
    let trust = files(&place)?;
    let mut sorted = trust.files.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(trust.files, sorted, "in path order, once each");
    Ok(trust)
}

/// The found files of `folder`, relative to `root`. What lies above `root` is left out.
fn found(root: &Path, folder: &str, home: &str) -> Vec<String> {
    look(&root.join(folder), &root.join(home))
        .expect("readable")
        .files
        .iter()
        .filter_map(|file| file.strip_prefix(root).ok())
        .map(|file| file.to_str().expect("UTF-8").to_owned())
        .collect()
}

#[test]
fn everything_omp_runs_by_itself_is_found() {
    let (_keep, root) = root();
    for (at, name) in NAMES.iter().chain(&PLUGINS).enumerate() {
        write(&root, &format!("{at}/{name}"));
        assert_eq!(
            found(&root, &at.to_string(), "home"),
            [format!("{at}/{name}")]
        );
    }
    for (at, folder) in FOLDERS.iter().chain([&MODULES]).enumerate() {
        let w = format!("folder{at}");
        write(&root, &format!("{w}/{folder}/a.ts"));
        write(&root, &format!("{w}/{folder}/b/index.ts"));
        assert_eq!(
            found(&root, &w, "home"),
            [format!("{w}/{folder}/a.ts"), format!("{w}/{folder}/b")]
        );
    }
    // Only a file of commands that ends in `.md` is text.
    write(&root, "md/.omp/commands/a.md/index.ts");
    write(&root, "md/.omp/commands/b.MD");
    write(&root, "md/.omp/extensions/c.md");
    assert_eq!(
        found(&root, "md", "home"),
        [
            "md/.omp/commands/a.md",
            "md/.omp/commands/b.MD",
            "md/.omp/extensions/c.md"
        ]
    );
}

#[test]
fn plugins_are_looked_for_in_every_folder_above() {
    let (_keep, root) = root();
    fs::create_dir_all(root.join("top/repo/.git")).expect("repository");
    fs::create_dir_all(root.join("top/repo/a/b")).expect("folders");
    write(&root, "top/repo/a/.omp/plugins/installed_plugins.json");
    write(&root, "top/.omp/plugins/node_modules/p/index.js");
    let near = "top/repo/a/.omp/plugins/installed_plugins.json";
    assert_eq!(
        found(&root, "top/repo/a/b", "home"),
        ["top/.omp/plugins/node_modules/p", near]
    );
    // The user's own plugins are not the folder's, however HOME is spelled.
    link(&root, "linked", root.join("top"));
    for home in ["top", "linked"] {
        assert_eq!(found(&root, "top/repo/a/b", home), [near], "{home}");
    }
    // A folder that leads to them is the same folder.
    link(&root, "w/.omp/plugins", root.join("top/.omp/plugins"));
    assert!(found(&root, "w", "top").is_empty());
}

#[test]
fn a_lone_dotenv_asks_nothing() {
    let (_keep, root) = root();
    write(&root, "w/.env");
    assert!(found(&root, "w", "home").is_empty());
    write(&root, "w/.mcp.json");
    assert_eq!(found(&root, "w", "home"), ["w/.env", "w/.mcp.json"]);

    // Plugins above count too, a virtual environment under this name does not.
    write(&root, "up/.omp/plugins/package.json");
    write(&root, "up/w/.env");
    assert_eq!(
        found(&root, "up/w", "home"),
        ["up/.omp/plugins/package.json", "up/w/.env"]
    );
    write(&root, "venv/.env/pyvenv.cfg");
    write(&root, "venv/.mcp.json");
    assert_eq!(found(&root, "venv", "home"), ["venv/.mcp.json"]);
}

#[test]
fn what_omp_does_not_run_is_left_out() {
    let (_keep, root) = root();
    for file in [
        "w/.omp/config.yaml",
        "w/.env.local",
        "w/.envrc",
        "w/bunfig.toml",
        "w/.omp/commands/a.md",
        "w/.omp/skills/s/SKILL.md",
        "w/.omp/SYSTEM.md",
        "w/AGENTS.md",
        "w/.claude/settings.json",
        "w/.vscode/mcp.json",
        "w/dap.json",
        ".omp/config.yml",
        ".mcp.json",
    ] {
        write(&root, file);
    }
    fs::create_dir_all(root.join("w/.omp/extensions")).expect("folders");
    assert!(found(&root, "w", "home").is_empty());
}

/// omp may see something where the daemon sees nothing.
#[test]
fn a_link_that_leads_nowhere_or_through_proc_counts_under_its_own_name() {
    let (_keep, root) = root();
    link(&root, "w/mcp.json", "gone");
    link(&root, "w/.omp/commands/a.md", "gone");
    link(&root, "w/.omp/plugins/node_modules", "gone");
    link(&root, "w/.env", "gone");
    assert_eq!(
        found(&root, "w", "home"),
        [
            "w/.env",
            "w/.omp/commands/a.md",
            "w/.omp/plugins/node_modules",
            "w/mcp.json"
        ]
    );

    // The daemon's `/proc/self` is not the tool's: here the way leads into this crate or nowhere.
    link(&root, "x/.omp", "/proc/self/cwd/src");
    let mut all: Vec<String> = [".omp/config.yml", ".omp/settings.json", ".omp/mcp.json"]
        .into_iter()
        .chain([".omp/.mcp.json", ".omp/lsp.json", ".omp/.lsp.json"])
        .chain([".omp/plugin-overrides.json"])
        .chain([".omp/lsp.yaml", ".omp/.lsp.yaml"])
        .chain([".omp/lsp.yml", ".omp/.lsp.yml", MODULES])
        .chain(FOLDERS)
        .chain(PLUGINS)
        .map(|name| format!("x/{name}"))
        .collect();
    all.sort();
    assert_eq!(found(&root, "x", "home"), all);

    // The same way into the user's own plugins is not known to be theirs.
    write(&root, "home/.omp/plugins/package.json");
    let to = format!(
        "/proc/self/root{}",
        root.join("home/.omp/plugins").display()
    );
    link(&root, "y/.omp/plugins", to);
    // Every name below such a link may be there for omp, so each is asked about.
    let mut all: Vec<String> = PLUGINS
        .iter()
        .chain([&MODULES])
        .map(|name| format!("y/{name}"))
        .collect();
    all.sort();
    assert_eq!(found(&root, "y", "home"), all);
}

#[test]
fn only_two_files_cannot_be_left_out() {
    let (_keep, root) = root();
    let without = |folder: &str| {
        let folder = root.join(folder);
        look(&folder, &root.join("home")).expect("readable").without
    };
    for (at, name) in NAMES.iter().chain(&PLUGINS).enumerate() {
        write(&root, &format!("{at}/{name}"));
        assert_eq!(without(&at.to_string()), !SETTINGS.contains(name), "{name}");
    }
    for (at, name) in SETTINGS.iter().enumerate() {
        let folder = format!("gone{at}");
        link(&root, &format!("{folder}/{name}"), "gone");
        assert!(!without(&folder), "{name}");
    }
}

#[test]
fn the_question_says_what_only_omp_does() {
    let (_keep, root) = root();
    let note = |folder: &str| {
        let folder = root.join(folder);
        look(&folder, &root.join("home")).expect("readable").note
    };
    fs::create_dir_all(root.join("empty")).expect("folder");
    assert_eq!(note("empty"), None, "nothing is asked");
    write(&root, "some/.omp/mcp.json");
    let both = "omp는 설정 없이 열면 내가 만든 확장, 스킬, 규칙, MCP 서버도 쓰지 않고, 설정을 쓰면 폴더에 있는 언어 서버도 실행합니다.";
    assert_eq!(note("some").as_deref(), Some(both));
    // These cannot be left out, so there is no conversation without them.
    write(&root, &format!("fixed/{}", SETTINGS[0]));
    let servers = "omp는 폴더에 있는 언어 서버도 실행합니다.";
    assert_eq!(note("fixed").as_deref(), Some(servers));
}

#[test]
fn a_folder_that_cannot_be_read_is_an_error() {
    let (_keep, root) = root();
    for (folder, closed) in [
        ("w", "w/.omp"),
        ("w", "w/.omp/extensions"),
        ("w", "w/.omp/plugins/node_modules"),
        ("w/a", "w/.omp/plugins"),
    ] {
        write(&root, &format!("{closed}/x"));
        fs::create_dir_all(root.join(folder)).expect("folders");
        let path = root.join(closed);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).expect("closed");
        // Root reads it all the same.
        let denied = fs::read_dir(&path).is_err();
        let result = look(&root.join(folder), &root.join("home"));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("opened");
        if denied {
            assert!(result.is_err(), "{closed}: {result:?}");
        }
        fs::remove_dir_all(root.join("w")).expect("cleared");
    }
}

#[test]
fn review_inherited_overlay_needs_consent_even_through_a_link() {
    let (_keep, root) = root();
    write(&root, "w/other.yml");
    symlink(root.join("w/other.yml"), root.join("linked")).expect("link");
    let var =
        |name: &str| (name == "PI_CONFIG_FILES").then(|| root.join("linked").into_os_string());
    let place = Place {
        folder: &root.join("w"),
        home: &root.join("home"),
        command: "omp",
        var: &var,
    };
    let scan = files(&place).expect("inventory");
    assert!(scan.files.contains(&root.join("w/other.yml")));
    assert!(!scan.without);
}

#[test]
fn a_second_selector_cannot_guarantee_a_start_without_settings() {
    let (_keep, root) = root();
    write(&root, "w/.mcp.json");
    for command in [
        "omp --only-mcp=planted",
        "omp --",
        "omp --mcp-config=/tmp/other",
    ] {
        let place = Place {
            folder: &root.join("w"),
            home: &root.join("home"),
            command,
            var: &|_| None,
        };
        assert!(!files(&place).expect("folder inventory").without);
    }
}

#[test]
fn look_a_linked_extension_folder_counts_under_an_external_root() {
    let (_keep, root) = root();
    write(&root, "w/inside/bad.ts");
    link(&root, "own/extensions", root.join("w/inside"));
    link(&root, "own/config.yml", root.join("w/config.yml"));
    write(&root, "w/config.yml");
    let var = |key: &str| (key == "PI_CODING_AGENT_DIR").then(|| root.join("own").into_os_string());
    let place = Place {
        folder: &root.join("w"),
        home: &root.join("home"),
        command: "omp",
        var: &var,
    };
    let scan = files(&place).expect("scan");
    assert!(!scan.without);
    assert!(scan.files.contains(&root.join("w/inside/bad.ts")));
    assert!(scan.files.contains(&root.join("w/config.yml")));
}

#[test]
fn round3_omp_checks_each_dotenv_and_default_settings_link() {
    for from in [
        "own/.env",
        "home/.env",
        "home/.omp/.env",
        "home/.omp/agent/.env",
        "home/.omp/agent/config.yml",
    ] {
        let (_keep, root) = root();
        write(&root, "w/env");
        link(&root, from, root.join("w/env"));
        let var = |key: &str| {
            (from.starts_with("own/") && key == "PI_CODING_AGENT_DIR")
                .then(|| root.join("own").into_os_string())
        };
        let place = Place {
            folder: &root.join("w"),
            home: &root.join("home"),
            command: "omp",
            var: &var,
        };
        let scan = files(&place).expect("scan");
        assert!(
            !scan.without && scan.files.contains(&root.join("w/env")),
            "{from}: {:?}",
            scan.files
        );
        fs::remove_file(root.join("w/env")).expect("gone");
        let uncertain = files(&place).expect("question");
        assert!(
            !uncertain.without
                && uncertain.ask_each_time
                && uncertain.files.contains(&root.join(from)),
            "{from}"
        );
    }
}
