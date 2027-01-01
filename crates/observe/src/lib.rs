//! Bounded log observation. Execution/container management remains in its own domain.
mod container;
pub mod docker_ports;
pub use docker_ports::PublishedPorts;
mod host;
mod host_model;
mod host_service;
mod logs;
mod model;
mod performance;
mod ports;
mod problem_ingest;
mod problem_lsp;
pub use problem_lsp::LspProblems;
mod problem_model;
mod problem_store;
mod problems;
pub use problem_ingest::ProblemBatch;
pub use problem_model::*;
pub use problem_store::ProblemRun;
pub use problems::extract;
#[cfg(test)]
mod problems_tests;
mod processes;
mod search;
mod service;
mod sources;
mod system;
mod task_resources;
mod termination;
pub use termination::{
    PortBinding, PortResolution, PortState, ProcessResolution, TerminationQuery, TerminationStatus,
};
mod unit_model;
mod units;
use devbox_protocol::{Exporter, method, topic};
pub use host::ProcFs;
pub use host_model::*;
pub use model::*;
pub use performance::daemon_performance;
pub use ports::{is_listening, is_listening_in, ports_listening_in, run_ports_listening_in};
pub use service::ObserveService;
pub use sources::{ResolvedSource, validate_sources};
pub use task_resources::*;
pub use unit_model::*;
method!(pub ResolveLocation = "observe.resolve_location", query, ResolveFileLocation => FileLocation, ObserveError);
method!(pub LogsOpen = "logs.open", stream, OpenLogs => devbox_protocol::StreamOpened, ObserveError);
method!(pub LogsSearch = "logs.search", query, SearchLogs => SearchResult, ObserveError);
method!(pub LogsQuote = "logs.quote", query, QuoteLogs => LogQuote, ObserveError);
method!(pub ObservePortList = "observe.port_list", query, PortListQuery => PortList, ObserveError);
method!(pub ObserveProcesses = "observe.processes", query, ProcessesQuery => Vec<ProcessInfo>, ObserveError);
method!(pub ObserveTaskResources = "observe.task_resources", query, TaskResourcesQuery => TaskResources, ObserveError);
method!(pub ObserveTerminationStatus = "observe.termination_status", query, TerminationQuery => TerminationStatus, ObserveError);
method!(pub ObserveKill = "observe.kill", mutation(always), KillProcess => KillResult, ObserveError);
method!(pub ObserveSystem = "observe.system", query, ObserveQuery => SystemInfo, ObserveError);
method!(pub ObserveUnits = "observe.units", query, ObserveQuery => UnitsResult, ObserveError);
method!(pub ObserveProblems = "observe.problems", query, ProblemsQuery => ProblemsResult, ObserveError);
topic!(pub ObserveProblemsChanged = "observe.problems.changed", ProblemsChange);
pub fn export<X: Exporter>(x: &mut X) {
    x.method::<ObserveProblems>();
    x.method::<ResolveLocation>();
    x.topic::<ObserveProblemsChanged>();
    x.method::<ObservePortList>();
    x.method::<ObserveProcesses>();
    x.method::<ObserveTaskResources>();
    x.method::<ObserveKill>();
    x.method::<ObserveTerminationStatus>();
    x.method::<ObserveSystem>();
    x.method::<ObserveUnits>();
    x.method::<LogsOpen>();
    x.method::<LogsSearch>();
    x.method::<LogsQuote>();
}
pub(crate) type R<T> = Result<T, devbox_protocol::Fail<ObserveError>>;
pub(crate) const MAX_LINE: usize = 3 * 1024 * 1024 + 128;
pub(crate) const MAX_SOURCES: usize = 8;
#[cfg(test)]
mod container_tests;
#[cfg(test)]
mod logs_tests;
#[cfg(test)]
mod stream_tests;

#[cfg(test)]
mod ports_tests;
#[cfg(test)]
mod processes_tests;
#[cfg(test)]
mod system_tests;
#[cfg(test)]
mod unit_timer_tests;
#[cfg(test)]
mod units_tests;

#[cfg(test)]
mod problem_ingest_tests;
