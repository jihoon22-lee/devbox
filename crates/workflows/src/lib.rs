//! Versioned graphs and durable workflow receipts. Runtime and chat effects
//! are deliberately outside this crate, in the daemon's application channel.
mod automation;
mod engine;
mod model;
mod permit;
mod store;

#[cfg(test)]
mod contract_tests;

pub use automation::*;
use devbox_protocol::{Exporter, Fail, method, topic};
pub use engine::{new_run, settle, shared, validate};
pub use model::*;
pub use permit::{DelegationCondition, DeliveryCondition, DeliveryPermit};
pub use store::WorkflowStore;

pub type R<T> = Result<T, Fail<WorkflowError>>;

pub const MIGRATIONS: &[devbox_core::Migration] = &[devbox_core::Migration {
    domain: "workflows",
    version: 1,
    sql: include_str!("workflows_1.sql"),
}];

method!(pub WorkflowsList = "workflows.list", query, WorkflowQuery => WorkflowList, WorkflowError);
method!(pub WorkflowsSave = "workflows.save", mutation(always), WorkflowDefinition => WorkflowDefinition, WorkflowError);
method!(pub WorkflowsDefinition = "workflows.definition", query, WorkflowKey => WorkflowDefinition, WorkflowError);
method!(pub WorkflowsRevision = "workflows.revision", query, WorkflowRevision => WorkflowDefinition, WorkflowError);
method!(pub WorkflowsPreview = "workflows.preview", query, WorkflowKey => WorkflowPreview, WorkflowError);
method!(pub WorkflowsStart = "workflows.start", mutation(always), StartWorkflow => WorkflowRun, WorkflowError);
method!(pub WorkflowsRun = "workflows.run", query, WorkflowKey => WorkflowRun, WorkflowError);
method!(pub WorkflowsPause = "workflows.pause", mutation(always), ControlWorkflow => WorkflowRun, WorkflowError);
method!(pub WorkflowsResume = "workflows.resume", mutation(always), ControlWorkflow => WorkflowRun, WorkflowError);
method!(pub WorkflowsCancel = "workflows.cancel", mutation(always), ControlWorkflow => WorkflowRun, WorkflowError);
method!(pub WorkflowsConfirm = "workflows.confirm", mutation(always), ConfirmWorkflow => WorkflowRun, WorkflowError);
method!(pub WorkflowsAutomationPreview = "workflows.automation_preview", query, AutomationRequest => AutomationPreview, WorkflowError);
method!(pub WorkflowsGrant = "workflows.grant", mutation(always), AutomationApproval => AutomationGrant, WorkflowError);
method!(pub WorkflowsGrants = "workflows.grants", query, AutomationQuery => AutomationList, WorkflowError);
method!(pub WorkflowsRevoke = "workflows.revoke", mutation(always), RevokeAutomation => AutomationGrant, WorkflowError);
method!(pub WorkflowsAutomationStatus = "workflows.automation_status", query, AutomationStatusQuery => AutomationStatus, WorkflowError);
topic!(pub WorkflowsChangedTopic = "workflows.changed", WorkflowChanged);

pub fn export<X: Exporter>(x: &mut X) {
    x.method::<WorkflowsList>();
    x.method::<WorkflowsSave>();
    x.method::<WorkflowsDefinition>();
    x.method::<WorkflowsRevision>();
    x.method::<WorkflowsPreview>();
    x.method::<WorkflowsStart>();
    x.method::<WorkflowsRun>();
    x.method::<WorkflowsPause>();
    x.method::<WorkflowsResume>();
    x.method::<WorkflowsCancel>();
    x.method::<WorkflowsConfirm>();
    x.method::<WorkflowsAutomationPreview>();
    x.method::<WorkflowsGrant>();
    x.method::<WorkflowsGrants>();
    x.method::<WorkflowsRevoke>();
    x.method::<WorkflowsAutomationStatus>();
    x.topic::<WorkflowsChangedTopic>();
}
