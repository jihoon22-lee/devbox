//! The host endpoints of published containers. The daemon reads Docker and hands the rows in.
use crate::{ObserveError, PortInfo, R};
use devbox_protocol::Internal;

/// A container that holds its ports now.
#[derive(Debug, Clone)]
pub struct PublishedPorts {
    pub container_id: String,
    pub name: String,
    /// The `Ports` text of `docker ps`.
    pub ports: String,
    pub project_id: Option<String>,
}
const PAGE_BYTES: usize = 768 * 1024;

fn range(text: &str) -> Option<(u16, u16)> {
    let number = |s: &str| {
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse::<u16>().ok().filter(|n| *n > 0)
    };
    let (start, end) = text.split_once('-').unwrap_or((text, text));
    let (first, last) = (number(start)?, number(end)?);
    (first <= last).then_some((first, last))
}

/// One row per published host endpoint. Charge the entire range before copying its label.
pub fn parse(containers: &[PublishedPorts]) -> Option<Vec<PortInfo>> {
    let mut result = vec![];
    let mut remaining = PAGE_BYTES - 1;
    for container in containers {
        if container.ports.trim().is_empty() {
            continue;
        }
        let label = &container.name[..container.name.floor_char_boundary(256)];
        for mapping in container.ports.split(',').map(str::trim) {
            let (ports, proto) = mapping.rsplit_once('/')?;
            if !matches!(proto, "tcp" | "udp" | "sctp") {
                return None;
            }
            let Some((host, target)) = ports.split_once("->") else {
                range(ports)?;
                continue;
            };
            let (addr, port) = host.rsplit_once(':')?;
            let addr = match addr.strip_prefix('[') {
                Some(inner) => inner.strip_suffix(']')?,
                None => addr,
            };
            addr.parse::<std::net::IpAddr>().ok()?;
            let (first, last) = range(port)?;
            let (from, to) = range(target)?;
            if last - first != to - from {
                return None;
            }
            if proto == "sctp" {
                continue;
            }
            let count = usize::from(last - first) + 1;
            if result.len() + count > 4096
                || container.container_id.len() > remaining
                || container
                    .project_id
                    .as_ref()
                    .is_some_and(|id| id.len() > remaining)
            {
                return None;
            }
            // The last port has the most digits. Include JSON escaping and a separator.
            let row = PortInfo {
                port: last,
                proto: proto.into(),
                addr: addr.into(),
                pid: None,
                start_time_ms: None,
                process: None,
                run_id: None,
                container_id: Some(container.container_id.clone()),
                project_id: container.project_id.clone(),
                label: Some(label.into()),
                published_by: None,
            };
            let bytes = serde_json::to_vec(&row).ok()?.len() + 1;
            remaining = remaining.checked_sub(bytes.checked_mul(count)?)?;
            result.extend((first..=last).map(|port| PortInfo {
                port,
                ..row.clone()
            }));
        }
    }
    Some(result)
}

fn fits(rows: &[PortInfo]) -> R<bool> {
    let mut bytes = 1;
    let mut buffer = Vec::new();
    for row in rows {
        buffer.clear();
        serde_json::to_writer(&mut buffer, row).internal("measure port row")?;
        bytes += buffer.len() + 1;
        if bytes > PAGE_BYTES {
            return Ok(false);
        }
    }
    Ok(true)
}
/// The second value says whether the published endpoints fit beside the host listeners.
pub fn merge(mut host: Vec<PortInfo>, published: Vec<PortInfo>) -> R<(Vec<PortInfo>, bool)> {
    if !fits(&host)? {
        return Err(ObserveError::LimitExceeded.into());
    }
    let mut complete = true;
    if !published.is_empty() {
        let mut combined = host.clone();
        inherit_projects(&mut combined, &published);
        combined.extend(published);
        if fits(&combined)? {
            host = combined;
        } else {
            complete = false;
        }
    }
    host.sort_by(|a, b| {
        (a.port, &a.addr, &a.container_id).cmp(&(b.port, &b.addr, &b.container_id))
    });
    Ok((host, complete))
}
/// A host listener on a published endpoint names that container, and takes its project unless it
/// has one or belongs to a run: a run without a project is personal.
fn inherit_projects(host: &mut [PortInfo], published: &[PortInfo]) {
    for row in host {
        let Some(owner) = published
            .iter()
            .find(|p| (p.port, &p.proto, &p.addr) == (row.port, &row.proto, &row.addr))
        else {
            continue;
        };
        row.published_by = owner.container_id.clone();
        if row.label.is_none() {
            row.label = owner.label.clone();
        }
        if row.project_id.is_none() && row.run_id.is_none() {
            row.project_id = owner.project_id.clone();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_ports_reject_malformed_and_allow_unpublished() {
        for ports in ["", "80/tcp, 100-102/udp"] {
            assert!(of(ports).expect("valid").is_empty());
        }
        for ports in [
            "nonsense",
            "0/tcp",
            "90-89/udp",
            "127.0.0.1:80->bad/tcp",
            "127.0.0.1:80->80/what",
            "127.0.0.1:80-81->80/tcp",
        ] {
            assert!(of(ports).is_none(), "{ports}");
        }
    }
    #[test]
    fn review_ports_bound_labels_and_charge_expansion() {
        let mut row = PublishedPorts {
            container_id: "a".into(),
            name: "한".repeat(512),
            ports: "0.0.0.0:1->1/tcp".into(),
            project_id: None,
        };
        assert_eq!(
            parse(std::slice::from_ref(&row)).expect("one")[0]
                .label
                .as_deref()
                .expect("label")
                .len(),
            255
        );
        row.ports = "0.0.0.0:1-4096->1-4096/tcp".into();
        assert!(parse(&[row]).is_none());
    }
    fn published(project_id: Option<&str>) -> Vec<PortInfo> {
        parse(&[PublishedPorts {
            container_id: "0123456789ab".into(),
            name: "app-web-1".into(),
            ports: "0.0.0.0:8080->80/tcp, [::]:8080->80/tcp".into(),
            project_id: project_id.map(str::to_owned),
        }])
        .expect("fixture value")
    }
    fn host(addr: &str, port: u16, project_id: Option<&str>) -> PortInfo {
        PortInfo {
            port,
            proto: "tcp".into(),
            addr: addr.into(),
            pid: Some(7),
            process: Some("docker-proxy".into()),
            start_time_ms: Some(1),
            run_id: None,
            container_id: None,
            project_id: project_id.map(str::to_owned),
            label: None,
            published_by: None,
        }
    }
    fn of(ports: &str) -> Option<Vec<PortInfo>> {
        parse(&[PublishedPorts {
            container_id: "abc".into(),
            name: "web".into(),
            ports: ports.into(),
            project_id: None,
        }])
    }
    #[test]
    fn docker_ports_json_published_ipv4_ipv6_and_ranges() {
        let rows = of(
            "0.0.0.0:8080->80/tcp, [::]:8081->80/tcp, 127.0.0.1:9000-9002->9000-9002/udp, 80/tcp",
        )
        .expect("fixture value");
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[1].addr, "::");
        assert_eq!(rows[4].port, 9002);
        assert!(rows.iter().all(|r| r.container_id.as_deref() == Some("abc")
            && r.label.as_deref() == Some("web")
            && r.project_id.is_none()));
        assert!(of("0.0.0.0:1-65535->1-65535/tcp").is_none());
        assert!(of("nonsense->80/tcp").is_none());
    }
    #[test]
    fn host_port_inherits_the_container_project_without_overriding_its_own() {
        let published = published(Some("app"));
        let mut rows = vec![
            host("0.0.0.0", 8080, None),
            host("::", 8080, Some("run-project")),
            host("127.0.0.1", 8080, None),
            host("0.0.0.0", 8081, None),
            PortInfo {
                run_id: Some("personal".into()),
                ..host("0.0.0.0", 8080, None)
            },
        ];
        inherit_projects(&mut rows, &published);
        assert_eq!(rows[0].project_id.as_deref(), Some("app"));
        assert_eq!(
            rows[1].project_id.as_deref(),
            Some("run-project"),
            "a Devbox run or cwd attribution keeps priority"
        );
        assert_eq!(
            rows[2].project_id, None,
            "another address is another listener"
        );
        assert_eq!(rows[3].project_id, None, "another port");
        assert_eq!(rows[4].project_id, None, "a personal run stays personal");
        assert!(
            rows.iter().all(|r| r.container_id.is_none()),
            "a host process stays a host process"
        );
        let mut udp = vec![PortInfo {
            proto: "udp".into(),
            ..host("0.0.0.0", 8080, None)
        }];
        inherit_projects(&mut udp, &published);
        assert_eq!(udp[0].project_id, None, "protocols are not mixed");
    }
    #[test]
    fn a_host_port_names_the_container_that_published_it() {
        let mut run = host("::", 8080, None);
        (run.run_id, run.label) = (Some("run-1".into()), Some("web".into()));
        let (rows, complete) = merge(
            vec![
                host("0.0.0.0", 8080, None),
                host("127.0.0.1", 8080, None),
                PortInfo {
                    proto: "udp".into(),
                    ..host("0.0.0.0", 8080, None)
                },
                run,
            ],
            published(None),
        )
        .expect("fixture value");
        assert!(complete);
        let hosts: Vec<_> = rows.iter().filter(|r| r.pid.is_some()).collect();
        let found = |addr: &str, proto: &str| {
            *hosts
                .iter()
                .find(|r| r.addr == addr && r.proto == proto)
                .expect("host row")
        };
        let named = found("0.0.0.0", "tcp");
        assert_eq!(named.published_by.as_deref(), Some("0123456789ab"));
        assert_eq!(named.label.as_deref(), Some("app-web-1"));
        assert_eq!(named.container_id, None);
        for other in [found("127.0.0.1", "tcp"), found("0.0.0.0", "udp")] {
            assert_eq!((&other.published_by, &other.label), (&None, &None));
        }
        let run = found("::", "tcp");
        assert_eq!(run.published_by.as_deref(), Some("0123456789ab"));
        assert_eq!(
            run.label.as_deref(),
            Some("web"),
            "a run keeps its own name"
        );
        let wire = serde_json::to_value(found("127.0.0.1", "tcp")).expect("wire");
        assert!(wire.get("label").is_none() && wire.get("publishedBy").is_none());
    }
}
