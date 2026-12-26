//! Settings named by the profile and the environment inherited by Pi and omp.

use super::folder::{destination, found};
use crate::adapter::{
    Family, Place,
    checkout::{Seen, repository_root, seen},
};
use crate::profile::invocation;
use std::{
    collections::BTreeSet,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

const UNKNOWN: &str = "설정 경로를 확인할 수 없어 터미널에서만 열 수 있습니다. 프로필의 명령과 환경 변수에 설정 파일이나 폴더의 전체 경로를 적어 주세요.";

fn paths(
    family: Family,
    command: &str,
    home: &Path,
    var: &dyn Fn(&str) -> Option<OsString>,
) -> Option<Vec<PathBuf>> {
    let line = invocation(command, Some(home))?;
    let omp = family == Family::Omp;
    let mut paths = Vec::new();
    let effective = |key: &str| {
        line.assignments
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| OsString::from(v))
            .or_else(|| var(key))
    };
    let mut path = |value: &str| {
        if value.is_empty()
            || value.starts_with('~')
            || value.contains(['$', ':', ',', ';', '\n', '\r', '\0'])
        {
            return None;
        }
        let path = PathBuf::from(value);
        // omp may start apart from the checkout.
        if omp && !path.is_absolute() {
            return None;
        }
        paths.push(path);
        Some(())
    };
    for key in [
        "PI_CODING_AGENT_DIR",
        "PI_CONFIG_DIR",
        "PI_CONFIG_FILES",
        "OMP_CODING_AGENT_DIR",
        "OMP_CONFIG_DIR",
        "OMP_CONFIG_FILES",
    ] {
        if !omp && key != "PI_CODING_AGENT_DIR" {
            continue;
        }
        if let Some(value) = effective(key) {
            path(value.to_str()?)?;
        }
    }
    if omp {
        if ["OMP_PROFILE", "PI_PROFILE"]
            .iter()
            .any(|key| effective(key).is_some())
        {
            return None;
        }
        let mut args = line.words[1..].iter();
        while let Some(arg) = args.next() {
            if arg == "--config" {
                path(args.next()?)?;
            } else if let Some(value) = arg.strip_prefix("--config=") {
                path(value)?;
            } else if arg == "--profile" || arg.starts_with("--profile=") {
                return None;
            }
        }
    }
    if line.assignments.iter().any(|(key, _)| key == "HOME") {
        let moved = PathBuf::from(effective("HOME")?);
        if !moved.is_absolute() || (command.contains('~') || command.contains("$HOME")) {
            return None;
        }
        if omp && present(&moved.join(".env")) {
            path(moved.join(".env").to_str()?)?;
        }
        path(moved.join(if omp { ".omp" } else { ".pi" }).to_str()?)?;
    }
    Some(paths)
}

/// Runs before capability discovery too, so an ambiguous profile has a reason
/// even when no work folder has been chosen.
pub fn terminal(
    family: Family,
    command: &str,
    var: &dyn Fn(&str) -> Option<OsString>,
) -> Option<&'static str> {
    if !matches!(family, Family::Pi | Family::Omp) {
        return None;
    }
    let home = var("HOME").map(PathBuf::from).unwrap_or_default();
    let Some(paths) = paths(family, command, &home, var) else {
        return Some(UNKNOWN);
    };
    (family != Family::Omp
        && paths
            .iter()
            .any(|p| p.is_absolute() && destination(p).is_err()))
    .then_some(UNKNOWN)
}

fn present(path: &Path) -> bool {
    !matches!(seen(path), Ok(Seen::Absent))
}

/// A home environment file can restore an override we removed. Before
/// consent we also cannot tell whether a linked setting belongs to the work folder.
pub fn private_home(home: &Path) -> bool {
    if present(&home.join(".env")) {
        return true;
    }
    let config = home.join(".omp");
    for base in [config.clone(), config.join("agent")] {
        if !present(&base) {
            continue;
        }
        if base.is_symlink() || present(&base.join(".env")) {
            return true;
        }
        for name in CHILDREN {
            let path = base.join(name);
            if !present(&path) {
                continue;
            }
            if !destination(&path).is_ok_and(|real| real == path)
                || !found(&path, &[""], &[])
                    .is_ok_and(|entries| entries.iter().all(|p| !p.is_symlink()))
            {
                return true;
            }
        }
    }
    false
}

pub fn inventory(
    family: Family,
    place: &Place<'_>,
    all: &mut BTreeSet<PathBuf>,
) -> io::Result<bool> {
    let mut paths = paths(family, place.command, place.home, place.var)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, UNKNOWN))?;
    if family == Family::Omp {
        // omp loads these even with a separate working directory and no
        // explicit settings root. A dangling link still needs a decision.
        paths.extend(
            [".env", ".omp"]
                .map(|name| place.home.join(name))
                .into_iter()
                .filter(|p| present(p)),
        );
    }
    if paths.is_empty() {
        return Ok(false);
    }
    let root = repository_root(place.folder)?.unwrap_or(place.folder);
    let inside =
        |p: &Path| p.starts_with(root) || (p != Path::new("/") && place.folder.starts_with(p));
    let mut unresolved = BTreeSet::new();
    let mut resolve = |path: &Path| match destination(path) {
        Ok(real) => Ok(Some(real)),
        Err(_) if family == Family::Omp => {
            unresolved.insert(path.to_owned());
            Ok(None)
        }
        Err(error) => Err(error),
    };
    let mut local = false;
    for path in paths {
        let given = place.folder.join(path);
        let Some(real) = resolve(&given)? else {
            continue;
        };
        if inside(&given) || inside(&real) {
            local = true;
            if inside(&given) {
                all.insert(given.clone());
            }
            all.insert(real.clone());
            if real.is_dir() {
                all.extend(found(&real, &[""], &[])?);
            }
        }
        if !real.is_dir() {
            continue;
        }
        // A settings root outside the checkout may point back into it,
        // including through an individual entry in an extension directory.
        for base in [real.clone(), real.join("agent")] {
            for child in CHILDREN {
                if *child == ".env" && family != Family::Omp {
                    continue;
                }
                let given = base.join(child);
                if !present(&given) {
                    continue;
                }
                let Some(resolved) = resolve(&given)? else {
                    continue;
                };
                let local_child = inside(&given) || inside(&resolved);
                if local_child {
                    local = true;
                    all.insert(resolved.clone());
                }
                let entries = match found(&resolved, &[""], &[]) {
                    Ok(entries) => entries,
                    Err(_) if family == Family::Omp => {
                        all.insert(given);
                        local = true;
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                for entry in entries {
                    if local_child {
                        all.insert(entry);
                    } else if entry.is_symlink()
                        && let Some(target) = resolve(&entry)?
                        && inside(&target)
                    {
                        all.insert(target);
                        local = true;
                    }
                }
            }
        }
    }
    local |= !unresolved.is_empty();
    all.extend(unresolved);
    Ok(local)
}

const CHILDREN: &[&str] = &[
    ".env",
    "settings.json",
    "config.yml",
    "config.yaml",
    "mcp.json",
    ".mcp.json",
    "plugin-overrides.json",
    "lsp.json",
    "lsp.yml",
    "lsp.yaml",
    ".lsp.json",
    ".lsp.yml",
    ".lsp.yaml",
    "extensions",
    "hooks/pre",
    "hooks/post",
    "tools",
    "commands",
    "plugins",
    "plugins/node_modules",
    "skills",
    "prompts",
    "themes",
    "SYSTEM.md",
    "APPEND_SYSTEM.md",
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_unresolved_overrides_are_terminal_only() {
        let inherited = |_: &str| Some(OsString::from("$UNKNOWN/file"));
        assert!(terminal(Family::Omp, "omp", &inherited).is_some());
        assert!(terminal(Family::Pi, "pi", &inherited).is_some());
        assert!(terminal(Family::Omp, "PI_CONFIG_FILES=relative omp", &|_| None).is_some());
        assert!(terminal(Family::Pi, "env PI_CODING_AGENT_DIR=mine pi", &inherited).is_none());
    }
}
