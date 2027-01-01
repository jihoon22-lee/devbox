//! Execution definitions owned by a project file or by this PC.
mod container_model;
mod containers;
pub use container_model::*;
pub use containers::DockerContainers;
mod docker_read;
pub use docker_read::{DockerRead, DockerUnread, ReadAge};
pub mod cron;
mod defs;
mod dependency;
#[cfg(test)]
mod dependency_tests;
pub mod detect;
pub use detect::{DefinitionKind, DetectRuns, Suggestion, SuggestionSource};
mod agent_test;
mod evidence;
pub use evidence::CriterionScope;
pub mod evidence_model;
mod execution;
mod windows_copy;
mod windows_copy_service;
mod windows_copy_store;
mod windows_observation;
mod windows_probe_cadence;
mod windows_ready;
pub use agent_test::AgentTestRequest;
pub mod exit_record;
#[cfg(test)]
mod fake_manager_test_support;
mod folder_identity;
mod graph;
pub mod launch;
#[cfg(test)]
mod launch_tests;
pub mod logfile;
mod model;
mod overview;
mod overview_model;
mod overview_read;
mod overview_rows;
mod owner;
mod owner_schema;
#[cfg(test)]
mod owner_schema_tests;
mod personal;
mod personal_env;
#[cfg(test)]
mod personal_run_tests;
mod personal_schedule;
#[cfg(test)]
mod personal_tests;
mod reconcile;
mod run_index;
#[cfg(test)]
mod run_index_tests;
mod run_model;
mod run_store;
mod schedule_digest;
#[cfg(test)]
mod schedule_digest_tests;
mod schedule_model;
mod schedule_results;
mod schedule_service;
mod schedule_store;
mod schedule_timers;
pub mod scheduler;
mod service;
mod storage_usage;
mod store;
mod watch;
pub mod windows;
pub use defs::{MergedDefinitions, merge, validate_definition};
use devbox_core::Migration;
pub use devbox_projects::run_config::*;
use devbox_protocol::{Exporter, method, topic};
pub use execution::{
    ExecutionConfig, Readiness, ReadyCheck, StartedRun, WindowsObservation, WindowsPaths,
    WorktreeLocation,
};
pub use graph::PreparedGraph;
pub use model::*;
pub use overview_model::*;
pub use owner::RunOwner;
pub use personal::{FolderCheck, PERSONAL_DEFINITIONS};
pub use run_model::*;
pub use schedule_model::*;
pub use service::RuntimeService;
pub use windows_observation::WindowsHolder;
pub use windows_ready::WindowsListeners;

pub const MIGRATIONS: &[Migration] = &[
    Migration {
        domain: "runtime",
        version: 1,
        sql: store::MIGRATION_1,
    },
    Migration {
        domain: "runtime",
        version: 2,
        sql: run_store::MIGRATION_2,
    },
    Migration {
        domain: "runtime",
        version: 3,
        sql: schedule_store::MIGRATION_3,
    },
    Migration {
        domain: "runtime",
        version: 4,
        sql: windows_copy_store::MIGRATION_4,
    },
    Migration {
        domain: "runtime",
        version: 5,
        sql: schedule_store::MIGRATION_5,
    },
    Migration {
        domain: "runtime",
        version: 6,
        sql: run_index::MIGRATION_6,
    },
    Migration {
        domain: "runtime",
        version: 7,
        sql: owner_schema::MIGRATION_7,
    },
    Migration {
        domain: "runtime",
        version: 8,
        sql: include_str!("runtime_8.sql"),
    },
    Migration {
        domain: "workflows",
        version: 1,
        sql: include_str!("workflows_1.sql"),
    },
];

method!(pub RuntimeContainers = "runtime.containers", query, ContainersQuery => ContainersResult, ContainerError);
method!(pub RuntimeContainerAction = "runtime.container_action", mutation(reversible), ContainerActionParams => ContainerActionResult, ContainerError);
method!(pub RuntimeDetect = "runtime.detect", query, DetectRuns => Vec<Suggestion>, RuntimeError);
method!(pub RuntimeOverview = "runtime.overview", query, OverviewQuery => Overview, RuntimeError);
method!(pub RuntimeList = "runtime.list", query, ListRuns => DefinitionList, RuntimeError);
method!(pub ResolveRunFolder = "runtime.resolve_folder", query, ExecutionFolder => ExecutionFolder, RuntimeError);
method!(pub RuntimeDefine = "runtime.define", mutation, DefineRun => DefineResult, RuntimeError);
method!(pub RuntimeUndefine = "runtime.undefine", mutation(always), UndefineRun => devbox_protocol::Done, RuntimeError);
method!(pub RuntimeStart = "runtime.start", mutation, StartRun => Run, RuntimeError);
method!(pub RuntimeStop = "runtime.stop", mutation(reversible), RunId => Run, RuntimeError);
method!(pub RuntimeUndoStop = "runtime.undo_stop", mutation, UndoStop => Run, RuntimeError);
method!(pub RuntimeRestart = "runtime.restart", mutation, RunId => Run, RuntimeError);
method!(pub RuntimeExited = "runtime.exited", mutation(always), exit_record::Exited => devbox_protocol::Done, RuntimeError);
method!(pub RuntimeEvidence = "runtime.evidence", query, RunId => evidence_model::VerificationEvidence, RuntimeError);
method!(pub RuntimeLineage = "runtime.lineage", query, RunId => evidence_model::RunLineage, RuntimeError);
method!(pub RuntimeRecheck = "runtime.recheck", mutation(always), evidence_model::RecheckRun => Run, RuntimeError);
method!(pub RuntimeGet = "runtime.get", query, RunId => RunDetail, RuntimeError);
method!(pub RuntimeSummary = "runtime.summary", query, RunSummaryQuery => RunSummary, RuntimeError);
method!(pub RuntimeRuns = "runtime.runs", query, RunsQuery => RunsResult, RuntimeError);
method!(pub RuntimeSchedules = "runtime.schedules", query, SchedulesQuery => SchedulesResult, RuntimeError);
method!(pub RuntimePendingScheduleNotices = "runtime.pending_schedule_notices", query, PendingScheduleNoticesQuery => PendingScheduleNotices, RuntimeError);
method!(pub SchedulePreview = "runtime.schedule_preview", query, PersonalScheduleId => SchedulePreviewed, RuntimeError);
method!(pub ScheduleUseConfirm = "runtime.schedule_use", mutation, UseSchedule => devbox_protocol::Done, RuntimeError);
topic!(pub RuntimeChanged = "runtime.changed", RuntimeChange);

pub fn export<X: Exporter>(x: &mut X) {
    x.method::<RuntimeContainers>();
    x.method::<RuntimeContainerAction>();
    x.method::<RuntimeDetect>();
    x.method::<RuntimeSchedules>();
    x.method::<RuntimePendingScheduleNotices>();
    x.method::<SchedulePreview>();
    x.method::<ScheduleUseConfirm>();
    x.method::<RuntimeStart>();
    x.method::<RuntimeStop>();
    x.method::<RuntimeUndoStop>();
    x.method::<RuntimeRestart>();
    x.method::<RuntimeExited>();
    x.method::<RuntimeRuns>();
    x.method::<RuntimeSummary>();
    x.method::<RuntimeEvidence>();
    x.method::<RuntimeLineage>();
    x.method::<RuntimeRecheck>();
    x.method::<RuntimeGet>();
    x.method::<RuntimeList>();
    x.method::<RuntimeOverview>();
    x.method::<ResolveRunFolder>();
    x.method::<RuntimeDefine>();
    x.method::<RuntimeUndefine>();
    x.topic::<RuntimeChanged>();
}

type R<T> = Result<T, devbox_protocol::Fail<RuntimeError>>;

#[cfg(test)]
mod defs_tests;
#[cfg(test)]
mod service_tests;
#[cfg(test)]
mod undefine_tests;

#[cfg(test)]
mod scheduler_tests;

#[cfg(test)]
mod detect_tests;
#[cfg(test)]
mod unit_lookup_tests;

mod unit_lookup;
pub use unit_lookup::LiveUnitRun;

mod log_observation;
pub use log_observation::{RunLocationContext, RunLogMetadata, RunLogPage};

#[cfg(test)]
mod containers_tests;

pub mod secret_input;

#[cfg(test)]
mod windows_tests;

#[cfg(test)]
mod run_ui_tests;

#[cfg(test)]
mod agent_test_tests;

#[cfg(test)]
mod windows_copy_identity_tests;

#[cfg(test)]
mod windows_copy_lifecycle_tests;
#[cfg(test)]
mod windows_copy_store_tests;
#[cfg(test)]
mod windows_copy_test_support;

#[cfg(test)]
mod overview_page_tests;
#[cfg(test)]
mod overview_read_tests;
#[cfg(test)]
mod overview_tests;

#[cfg(test)]
mod owner_tests;
#[cfg(test)]
mod schema5_records_tests;
#[cfg(test)]
mod way_back_tests;
