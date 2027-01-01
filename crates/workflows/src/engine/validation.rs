use crate::{
    WorkflowAction as A, WorkflowDefinition, WorkflowError as Error, WorkflowStep, WorkflowWait,
    WorkflowWhen,
};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

type Checked = Result<(), Error>;
pub(crate) const MAX_DEFINITION: usize = 128 * 1024;
const TEST: &str = "[agent] test";

pub(crate) fn uuid(id: &str, request: bool) -> Checked {
    let parsed = Uuid::parse_str(id).map_err(|_| Error::InvalidInput)?;
    if parsed.is_nil()
        || parsed.to_string() != id
        || (request
            && (parsed.get_version_num() != 4 || parsed.get_variant() != uuid::Variant::RFC4122))
    {
        return Err(Error::InvalidInput);
    }
    Ok(())
}

pub(crate) fn text(value: &str, max: usize, multiline: bool) -> Checked {
    if value.len() > max {
        return Err(Error::Limit);
    }
    let hidden = |ch: char| {
        matches!(ch,
        '\u{00ad}'|'\u{034f}'|'\u{061c}'|'\u{115f}'|'\u{1160}'|'\u{180e}'|
        '\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|
        '\u{3164}'|'\u{feff}'|'\u{ffa0}')
    };
    if value.trim().is_empty()
        || value.chars().any(|ch| {
            hidden(ch) || (ch.is_control() && !(multiline && matches!(ch, '\r' | '\n' | '\t')))
        })
    {
        return Err(Error::InvalidInput);
    }
    Ok(())
}

pub(crate) fn opaque(value: &str) -> Checked {
    text(value, 128, false)?;
    if matches!(value, "." | "..")
        || !value
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '.' | '-' | '_' | ':'))
    {
        return Err(Error::InvalidInput);
    }
    Ok(())
}

pub(crate) fn instruction(value: &str) -> Checked {
    text(value, 16 * 1024, true)?;
    if value.contains(['\r', '\t']) || value.trim_start().starts_with('/') {
        return Err(Error::InvalidInput);
    }
    Ok(())
}

fn branch(value: &str) -> Checked {
    text(value, 256, false)?;
    if value.starts_with('-')
        || value.ends_with('.')
        || value == "@"
        || value.contains("..")
        || value.contains("@{")
        || value.contains(['~', '^', ':', '?', '*', '[', '\\'])
        || value.chars().any(char::is_whitespace)
        || value
            .split('/')
            .any(|s| s.is_empty() || s.starts_with('.') || s.ends_with(".lock"))
    {
        return Err(Error::InvalidInput);
    }
    Ok(())
}

type Conditions = HashMap<usize, WorkflowWhen>;
fn merge(path: &mut Conditions, index: usize, on: WorkflowWhen) -> Checked {
    let old = path.entry(index).or_insert(WorkflowWhen::Settled);
    if *old == WorkflowWhen::Settled {
        *old = on;
    } else if on != WorkflowWhen::Settled && *old != on {
        return Err(Error::InvalidInput);
    }
    Ok(())
}

/// Each incoming edge is required. Keep all transitive conditions and, for
/// a relay, constrain its source as well. This rejects impossible joins.
fn paths(d: &WorkflowDefinition, index: &HashMap<&str, usize>) -> Result<Vec<Conditions>, Error> {
    let mut pending = vec![];
    for step in &d.steps {
        let mut edges = HashSet::new();
        for edge in &step.needs {
            if !index.contains_key(edge.step.as_str()) || !edges.insert(&edge.step) {
                return Err(Error::InvalidInput);
            }
        }
        if let A::Branch { source } = &step.action
            && (step.needs.len() != 1
                || step.needs[0].step != *source
                || step.needs[0].on != WorkflowWhen::Settled)
        {
            return Err(Error::InvalidInput);
        }
        pending.push(edges.len());
    }
    let mut order = Vec::new();
    while order.len() < d.steps.len() {
        let Some(next) = pending.iter().position(|n| *n == 0) else {
            return Err(Error::Cycle);
        };
        order.push(next);
        pending[next] = usize::MAX;
        for (i, s) in d.steps.iter().enumerate() {
            if s.needs.iter().any(|e| e.step == d.steps[next].id) {
                pending[i] -= 1;
            }
        }
    }
    let mut all = vec![Conditions::new(); d.steps.len()];
    for i in order {
        let mut path = Conditions::new();
        for edge in &d.steps[i].needs {
            let mut parent = index[edge.step.as_str()];
            for (&ancestor, &condition) in &all[parent] {
                merge(&mut path, ancestor, condition)?;
            }
            loop {
                merge(&mut path, parent, edge.on)?;
                let A::Branch { source } = &d.steps[parent].action else {
                    break;
                };
                parent = index[source.as_str()];
            }
        }
        all[i] = path;
    }
    Ok(all)
}

fn action<'a>(
    s: &'a WorkflowStep,
    d: &WorkflowDefinition,
    index: &HashMap<&str, usize>,
    path: &Conditions,
    targets: &mut HashSet<&'a str>,
) -> Checked {
    let shares = |keys: &[String]| {
        if keys.len() > 8 {
            return Err(Error::Limit);
        }
        let mut seen = HashSet::new();
        if keys.iter().any(|id| {
            !seen.insert(id) || !index.get(id.as_str()).is_some_and(|i| path.contains_key(i))
        }) {
            return Err(Error::InvalidInput);
        }
        Ok(())
    };
    match &s.action {
        A::Agent {
            project_id,
            base_branch,
            profile,
            instruction: input,
            share,
        } => {
            if s.label.chars().count() > 120 {
                return Err(Error::Limit);
            }
            text(project_id, 256, false)?;
            text(profile, 256, false)?;
            if let Some(value) = base_branch {
                branch(value)?;
            }
            instruction(input)?;
            shares(share)
        }
        A::FollowUp {
            task,
            instruction: input,
            share,
        } => {
            opaque(task)?;
            if !targets.insert(task) {
                return Err(Error::InvalidInput);
            }
            instruction(input)?;
            shares(share)
        }
        A::Check {
            project_id,
            definition,
            agent_step,
        } => {
            text(project_id, 256, false)?;
            text(definition, 128, false)?;
            if (definition == TEST) != agent_step.is_some()
                || definition.trim_start().starts_with('/')
            {
                return Err(Error::InvalidInput);
            }
            if let Some(id) = agent_step {
                let &i = index.get(id.as_str()).ok_or(Error::InvalidInput)?;
                if path.get(&i) != Some(&WorkflowWhen::Success)
                    || !matches!(&d.steps[i].action,A::Agent{project_id:project,..} if project==project_id)
                {
                    return Err(Error::InvalidInput);
                }
            }
            Ok(())
        }
        A::Wait {
            target: WorkflowWait::Task { id } | WorkflowWait::Run { id },
        } => opaque(id),
        A::Confirm { question } => text(question, 2048, true),
        A::Record { share } if share.is_empty() => Err(Error::InvalidInput),
        A::Record { share } => shares(share),
        A::Branch { .. } | A::Parallel {} => Ok(()),
    }
}

pub fn validate(d: &WorkflowDefinition) -> Checked {
    uuid(&d.id, false)?;
    text(&d.name, 200, false)?;
    if d.steps.is_empty() {
        return Err(Error::InvalidInput);
    }
    if d.steps.len() > 32
        || serde_json::to_vec(d)
            .map_err(|_| Error::InvalidInput)?
            .len()
            > MAX_DEFINITION
    {
        return Err(Error::Limit);
    }
    let mut index = HashMap::new();
    for (i, s) in d.steps.iter().enumerate() {
        if s.id.len() > 64 || s.needs.len() > 32 {
            return Err(Error::Limit);
        }
        if s.id.is_empty()
            || !s
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            || index.insert(s.id.as_str(), i).is_some()
        {
            return Err(Error::InvalidInput);
        }
        text(&s.label, 200, false)?;
    }
    let paths = paths(d, &index)?;
    let mut targets = HashSet::new();
    for (step, path) in d.steps.iter().zip(&paths) {
        action(step, d, &index, path, &mut targets)?;
    }
    Ok(())
}
