//! Memory only. A detail read must never advance the global process screen's CPU baseline.
use super::{Reading, ResourceProcess, ResourceSample, TaskResources, TaskResourcesQuery};
use crate::{ObserveError, ProcFs, R};
use std::collections::{HashMap, VecDeque};
use std::time::Instant;

const MAX_SAMPLES: usize = 60;
const MAX_TARGETS: usize = 32;

struct Baseline {
    process_ms: u64,
    counter_ms: Option<u64>,
    cpu_ns: Option<u64>,
    ticks: HashMap<(u32, u64), u64>,
}

#[derive(Default)]
struct Window {
    requested: Option<Instant>,
    epoch: Option<String>,
    previous: Option<Baseline>,
    samples: VecDeque<ResourceSample>,
}

#[derive(Default)]
pub(crate) struct History {
    recent: VecDeque<(TaskResourcesQuery, Window)>,
}

fn percent(previous: u64, current: u64, per_second: u64, ms: u64) -> Option<f64> {
    if ms == 0 || per_second == 0 || ms > 60_000 {
        return None;
    }
    Some(current.checked_sub(previous)? as f64 * 100_000.0 / per_second as f64 / ms as f64)
}

impl History {
    pub(super) fn record(
        &mut self,
        query: TaskResourcesQuery,
        reading: Reading,
        at_ms: i64,
        proc: &ProcFs,
        started: Instant,
    ) -> R<TaskResources> {
        // Different targets may overlap. A late answer cannot replace a more recent read.
        if self.recent.iter().any(|(key, window)| {
            key == &query && window.requested.is_some_and(|last| last > started)
        }) {
            return Err(ObserveError::StateChanged.into());
        }
        let mut window = self
            .recent
            .iter()
            .position(|(q, _)| q == &query)
            .and_then(|index| self.recent.remove(index))
            .map(|(_, window)| window)
            .unwrap_or_default();
        window.requested = Some(started);
        let output = window.record(reading, at_ms, proc);
        self.recent.push_front((query, window));
        self.recent.truncate(MAX_TARGETS);
        Ok(output)
    }
}

impl Window {
    fn record(&mut self, reading: Reading, at_ms: i64, proc: &ProcFs) -> TaskResources {
        if let Some(epoch) = reading.epoch
            && self.epoch.as_ref() != Some(&epoch)
        {
            self.epoch = Some(epoch);
            self.samples.clear();
            self.previous = None;
        }
        let previous = self.previous.take();
        let previous = previous.as_ref();
        let ticks: HashMap<_, _> = reading
            .processes
            .iter()
            .map(|p| ((p.pid, p.started), p.cpu_ticks))
            .collect();
        let mut processes = Vec::with_capacity(reading.processes.len());
        for row in &reading.processes {
            let cpu_percent = previous.and_then(|base| {
                let ms = reading.process_ms.checked_sub(base.process_ms)?;
                let before = *base.ticks.get(&(row.pid, row.started))?;
                percent(before, row.cpu_ticks, proc.ticks_per_second, ms)
            });
            let parent_pid = reading
                .processes
                .iter()
                .any(|p| p.pid == row.parent && p.pid != row.pid && p.started <= row.started)
                .then_some(row.parent);
            processes.push(ResourceProcess {
                pid: row.pid,
                parent_pid,
                name: row.name.clone(),
                start_time_ms: row.start_time_ms,
                cpu_percent,
                memory_bytes: row.memory,
            });
        }
        let (cpu_percent, memory_bytes) = match &reading.accounting {
            Some(unit) => {
                let cpu = previous.and_then(|base| {
                    let ms = reading.counter_ms?.checked_sub(base.counter_ms?)?;
                    percent(base.cpu_ns?, unit.cpu_ns?, 1_000_000_000, ms)
                });
                (cpu, unit.memory_bytes)
            }
            None if !reading.incomplete_processes => {
                // A pane has no cgroup counter. Do not present a sum spanning membership changes.
                let cpu = previous
                    .filter(|base| base.ticks.len() == ticks.len())
                    .and_then(|_| processes.iter().map(|p| p.cpu_percent).sum::<Option<f64>>());
                let memory = processes
                    .iter()
                    .map(|p| p.memory_bytes)
                    .fold(0, u64::saturating_add);
                (cpu, Some(memory))
            }
            None => (None, None),
        };
        if !reading.incomplete_processes || reading.accounting.is_some() {
            self.previous = Some(Baseline {
                process_ms: reading.process_ms,
                counter_ms: reading.counter_ms,
                cpu_ns: reading.accounting.and_then(|a| a.cpu_ns),
                ticks,
            });
        }
        let ports_complete = reading.ports_complete;
        self.samples.push_back(ResourceSample {
            at_ms,
            status: reading.status,
            cpu_percent,
            memory_bytes,
            process_count: (!reading.incomplete_processes).then_some(processes.len() as u32),
            port_count: ports_complete.then_some(reading.ports.len() as u32),
        });
        if self.samples.len() > MAX_SAMPLES {
            self.samples.pop_front();
        }
        TaskResources {
            attribution: reading.attribution,
            samples: self.samples.iter().cloned().collect(),
            processes,
            ports: reading.ports,
            ports_complete,
            limited: reading.limited,
        }
    }
}
