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
/// One row per published host endpoint. `None` when a text cannot be read or there are too many.
pub fn parse(containers: &[PublishedPorts]) -> Option<Vec<PortInfo>> {
    let mut result = vec![];
    for container in containers {
        for mapping in container.ports.split(',').map(str::trim) {
            // Exposed but unpublished container ports have no host endpoint.
            let Some((host, target)) = mapping.split_once("->") else {
                continue;
            };
            let (addr, port) = host.rsplit_once(':')?;
            let addr = addr.trim_matches(['[', ']']);
            addr.parse::<std::net::IpAddr>().ok()?;
            let (_, proto) = target.rsplit_once('/')?;
            if !matches!(proto, "tcp" | "udp") {
                continue;
            }
            let (first, last) = match port.split_once('-') {
                Some((a, b)) => (a.parse::<u16>().ok()?, b.parse::<u16>().ok()?),
                None => {
                    let port = port.parse::<u16>().ok()?;
                    (port, port)
                }
            };
            if first > last || u32::from(last) - u32::from(first) > 4096 {
                return None;
            }
            for port in first..=last {
                result.push(PortInfo {
                    port,
                    proto: proto.into(),
                    addr: addr.into(),
                    pid: None,
                    start_time_ms: None,
                    process: None,
                    run_id: None,
                    container_id: Some(container.container_id.clone()),
                    project_id: container.project_id.clone(),
                    label: Some(container.name.clone()),
                    published_by: None,
                });
                if result.len() > 4096 {
                    return None;
                }
            }
        }
    }
    Some(result)
}
/// Host rows and published rows as one list, in its order and within the response limit.
pub fn merge(mut host: Vec<PortInfo>, published: Vec<PortInfo>) -> R<Vec<PortInfo>> {
    inherit_projects(&mut host, &published);
    host.extend(published);
    host.sort_by(|a, b| {
        (a.port, &a.addr, &a.container_id).cmp(&(b.port, &b.addr, &b.container_id))
    });
    if serde_json::to_vec(&host)
        .internal("measure ports response")?
        .len()
        > 768 * 1024
    {
        return Err(ObserveError::LimitExceeded.into());
    }
    Ok(host)
}
/// A host listener on a published endpoint names that container, and takes its project unless it
/// has one.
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
        if row.project_id.is_none() {
            row.project_id = owner.project_id.clone();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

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
        let rows = merge(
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
