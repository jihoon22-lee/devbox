//! Resolve only the machine information visible in a privacy-filtered title.
use super::attribution::boundary;
use std::net::Ipv4Addr;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Machine {
    pub host: Option<String>,
    pub home: Option<String>,
    pub distro: Option<String>,
}

impl Machine {
    pub const fn unknown() -> Self {
        Self {
            host: None,
            home: None,
            distro: None,
        }
    }

    fn owns(&self, name: &str) -> bool {
        let Some(host) = self.host.as_deref() else {
            return false;
        };
        let host = host.trim_end_matches('.');
        let name = name.trim_end_matches('.');
        if name.is_empty() || name.contains('\0') {
            return false;
        }
        if host.contains('.') != name.contains('.') {
            fn short(name: &str) -> &str {
                name.split_once('.').map_or(name, |(short, _)| short)
            }
            short(host).eq_ignore_ascii_case(short(name))
        } else {
            host.eq_ignore_ascii_case(name)
        }
    }
}

fn local_editor(title: &str, machine: &Machine) -> bool {
    for tail in title.split_inclusive('[').skip(1) {
        let Some((tag, rest)) = tail.split_once(':') else {
            continue;
        };
        let Some((value, _)) = rest.split_once(']') else {
            // A nested '[' can start a bracketed SSH destination.
            if tag.eq_ignore_ascii_case("SSH") && rest.ends_with('[') {
                return false;
            }
            continue;
        };
        let value = value.trim();
        if tag.eq_ignore_ascii_case("SSH")
            && !machine.owns(value.rsplit('@').next().unwrap_or_default())
        {
            return false;
        }
        if tag.eq_ignore_ascii_case("WSL")
            && machine
                .distro
                .as_deref()
                .is_some_and(|d| !d.eq_ignore_ascii_case(value))
        {
            return false;
        }
    }
    true
}

fn version(host: &str) -> bool {
    let number = host.split('-').next().unwrap_or_default();
    !number.is_empty()
        && number.bytes().all(|c| c.is_ascii_digit() || c == b'.')
        && number.parse::<Ipv4Addr>().is_err()
}

/// The match starts just after '@'. The host may contain the mask substituted by Matcher.
fn prompt(tail: &str) -> Option<(&str, &str)> {
    let (host, after) = if let Some(rest) = tail.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        let address = host.split_once('%').map_or(host, |(ip, _)| ip);
        address.parse::<std::net::Ipv6Addr>().ok()?;
        (host, after)
    } else {
        let end = tail.find(|c: char| !(c.is_ascii_alphanumeric() || ".-_\0".contains(c)))?;
        tail.split_at(end)
    };
    if host.is_empty() {
        return None;
    }
    let colon = after.strip_prefix(':');
    let path = colon.unwrap_or(after).trim_start();
    if !path.starts_with(['/', '~']) {
        return None;
    }
    if colon.is_none()
        && (after.len() == path.len()
            || path[1..].chars().next().is_none_or(char::is_whitespace)
            || version(host))
    {
        return None;
    }
    Some((host, path))
}

pub(super) fn localize(title: &str, machine: &Machine) -> Option<String> {
    if !local_editor(title, machine) {
        return None;
    }
    let mut local = String::with_capacity(title.len());
    let mut cursor = 0;
    for (at, _) in title.match_indices('@') {
        if at < cursor {
            continue;
        }
        let Some((host, path)) = prompt(&title[at + 1..]) else {
            continue;
        };
        let user = title[cursor..at].rsplit(boundary).next()?;
        if user.is_empty() {
            continue;
        }
        let start = at - user.len();
        local.push_str(&title[cursor..start]);
        cursor = title.len() - path.len();
        if !machine.owns(host) {
            if title[..start]
                .trim_end()
                .chars()
                .next_back()
                .is_none_or(|ch| "|·•—–-\"“'()[]:".contains(ch))
            {
                return None;
            }
            // Keep the slash so this part of a command cannot become a project label.
            local.push('/');
            cursor += path
                .find(|c: char| c.is_whitespace() || "\"'‘’“”)]|".contains(c))
                .unwrap_or(path.len());
            continue;
        }
        if local.ends_with(':') {
            local.push(' ');
        }
        if let Some(rest) = path.strip_prefix('~') {
            let home = machine.home.as_deref()?.trim_end_matches('/');
            if home.rsplit('/').next() != Some(user)
                || !rest.is_empty() && !rest.starts_with('/') && !rest.starts_with(boundary)
            {
                return None;
            }
            local.push_str(home);
            cursor += 1;
        }
    }
    local.push_str(&title[cursor..]);
    Some(local)
}

#[cfg(test)]
#[path = "place_tests.rs"]
mod tests;
