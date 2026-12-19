//! Bind the single DRAFT launch argument to this accept installation and its loopback browser.
pub fn binding(source: &str, argument: &str, flags: &str, pid: u32) -> Option<String> {
    let (revision, port) = argument
        .strip_prefix("--devbox-draft-probe=")?
        .split_once(':')?;
    if source.len() != 40
        || !source
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        || revision != source
        || port.len() != 5
        || !matches!(port.parse::<u16>(), Ok(39000..=39899))
        || flags != format!("--remote-debugging-port={port} --remote-debugging-address=127.0.0.1")
    {
        return None;
    }
    Some(format!("{source}:{port}:{pid}"))
}

#[cfg(test)]
mod tests {
    use super::binding;

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn binds_only_the_compiled_source_and_exact_loopback_launch() {
        for port in [39000, 39899] {
            let arg = format!("--devbox-draft-probe={SHA}:{port}");
            let flags =
                format!("--remote-debugging-port={port} --remote-debugging-address=127.0.0.1");
            let bound = binding(SHA, &arg, &flags, 31).expect("dedicated launch");
            assert_eq!(bound, format!("{SHA}:{port}:31"));
            for bad in ["", "--self-check", &format!("{arg} "), &format!("{arg}:31")] {
                assert!(binding(SHA, bad, &flags, 31).is_none());
            }
            for bad in [
                "",
                &format!("{flags} --extra"),
                &flags.replace("127.0.0.1", "0.0.0.0"),
            ] {
                assert!(binding(SHA, &arg, bad, 31).is_none());
            }
            for bad in ["", &"b".repeat(40), &"x".repeat(40)] {
                assert!(binding(bad, &arg, &flags, 31).is_none());
            }
        }
    }

    #[test]
    fn refuses_a_missing_or_malformed_compiled_source() {
        let flags = "--remote-debugging-port=39000 --remote-debugging-address=127.0.0.1";
        for source in ["", &"A".repeat(40), &"x".repeat(40), &"a".repeat(39)] {
            let arg = format!("--devbox-draft-probe={source}:39000");
            assert!(binding(source, &arg, flags, 31).is_none());
        }
    }

    #[test]
    fn refuses_malformed_or_non_draft_port_even_if_browser_agrees() {
        for port in ["38999", "39900", "039000", "+39000", "39000\n", "39000\""] {
            let arg = format!("--devbox-draft-probe={SHA}:{port}");
            let flags =
                format!("--remote-debugging-port={port} --remote-debugging-address=127.0.0.1");
            assert!(binding(SHA, &arg, &flags, 31).is_none());
        }
    }
}
