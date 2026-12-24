//! The names of the systemd user scopes tools run in. Everything that makes or reads one uses
//! this, so both forms are known everywhere: devbox 1.0.x gave a task one name without a number,
//! which may still run after an update, and each later launch of a tool has its own number.
use crate::Instance;

/// Whether a scope with this `ActiveState` still runs. Only what is said to have ended does not: a
/// state this code does not know counts as running.
pub fn alive(active_state: &str) -> bool {
    !matches!(active_state, "inactive" | "failed")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentScope {
    pub instance: String,
    pub id: String,
    /// `None` for a name of 1.0.x.
    pub generation: Option<u32>,
}

impl AgentScope {
    pub fn unit(instance: &str, id: &str, generation: u32) -> String {
        format!("devbox-{instance}-agent-{id}-{generation}.scope")
    }

    /// A `systemctl` glob for every scope of task `id`, and of every task when `id` is empty. It
    /// can match another instance's scope too: read what it lists with `parse`.
    pub fn pattern(instance: &str, id: &str) -> String {
        format!("devbox-{instance}-agent-{id}*.scope")
    }

    pub fn parse(unit: &str) -> Option<Self> {
        let rest = unit.strip_suffix(".scope")?.strip_prefix("devbox-")?;
        let (instance, tail) = rest.rsplit_once("-agent-")?;
        Instance::parse(instance).ok()?;
        let (id, generation) = match tail.split_once('-') {
            Some((id, number)) => (id, Some(number)),
            None => (tail, None),
        };
        let hex = id.strip_prefix('a')?;
        if hex.len() != 32 || !hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return None;
        }
        let generation = match generation {
            Some(number) => {
                if number.starts_with('0') || !number.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                Some(number.parse().ok()?)
            }
            None => None,
        };
        Some(Self {
            instance: instance.into(),
            id: id.into(),
            generation,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_numbered_name_is_made_and_read_back() {
        let id = format!("a{}", "0".repeat(32));
        let unit = AgentScope::unit("prod", &id, 3);
        assert_eq!(unit, format!("devbox-prod-agent-{id}-3.scope"));
        assert_eq!(
            AgentScope::parse(&unit),
            Some(AgentScope {
                instance: "prod".into(),
                id: id.clone(),
                generation: Some(3),
            })
        );
        assert_eq!(
            AgentScope::parse(&AgentScope::unit("prod", &id, u32::MAX))
                .and_then(|scope| scope.generation),
            Some(u32::MAX)
        );
        assert_eq!(
            AgentScope::pattern("prod", &id),
            format!("devbox-prod-agent-{id}*.scope")
        );
    }

    #[test]
    fn a_name_without_a_number_and_an_instance_that_names_agent_are_read() {
        let id = format!("a{}", "0123456789abcdef".repeat(2));
        for instance in ["prod", "test-agent-x"] {
            assert_eq!(
                AgentScope::parse(&format!("devbox-{instance}-agent-{id}.scope")),
                Some(AgentScope {
                    instance: instance.into(),
                    id: id.clone(),
                    generation: None,
                })
            );
        }
    }

    #[test]
    fn other_names_are_not_agent_scopes() {
        let id = format!("a{}", "0".repeat(32));
        let short = format!("a{}", "0".repeat(31));
        let upper = format!("a{}", "A".repeat(32));
        for unit in [
            format!("devbox-prod-agent-{id}-0.scope"),
            format!("devbox-prod-agent-{id}-01.scope"),
            format!("devbox-prod-agent-{id}-4294967296.scope"),
            format!("devbox-prod-agent-{id}-3-4.scope"),
            format!("devbox-prod-agent-{id}-+3.scope"),
            format!("devbox-prod-agent-{id}-.scope"),
            format!("devbox-prod-agent-{short}.scope"),
            format!("devbox-prod-agent-{upper}.scope"),
            format!("devbox-prod-agent-{id}.service"),
            "devbox-prod-agent-run.scope".into(),
        ] {
            assert_eq!(AgentScope::parse(&unit), None, "{unit}");
        }
    }
}
