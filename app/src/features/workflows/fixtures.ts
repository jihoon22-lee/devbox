import type { AgentTask, AutomationGrant, Run, WorkflowDefinition, WorkflowList, WorkflowRun } from "../../rpc/gen/rpc";
import { chatTask, profiles, task } from "../agents/test-fixtures";
import { ProjectWire, projects } from "../projects/test-wire";

export const currentId = "8e889af0-65b0-4cc7-9174-359e876e9208";
export const runId = "a891c625-ccbc-404a-8b18-7fd16fe4712c";

export function snapshot(): WorkflowRun {
  const definition: WorkflowDefinition = {
    id: currentId,
    name: "발행 전 확인",
    version: 2,
    steps: [{ id: "gate", label: "검토", needs: [], action: { type: "confirm", question: "검토했나요?" } }],
  };
  return {
    id: runId,
    change: 3,
    definition,
    state: "active",
    createdMs: 10,
    updatedMs: 20,
    steps: [
      {
        step: "gate",
        state: "awaiting",
        requestId: null,
        cause: null,
        task: null,
        runId: null,
        attemptId: null,
        detail: null,
        draft: null,
      },
    ],
    bindings: [
      {
        step: "gate",
        marker: "binding",
        projectId: null,
        path: null,
        branch: null,
        profile: null,
        model: null,
        permission: null,
        detail: "명시적 확인이 필요합니다.",
      },
    ],
  };
}

export class WorkflowWire extends ProjectWire {
  run = snapshot();
  definition = snapshot().definition;
  rev = 1;
  grants: AutomationGrant[] = [];
  grantsNext: string | null = null;
  runs: Run[] = [];
  hold = new Set<string>();
  tasks: AgentTask[] = [
    chatTask("owned"),
    chatTask("other", "running"),
    task("terminal", "idle"),
    { ...chatTask("imported"), imported: true },
    { ...chatTask("delegated"), delegatedBy: "parent" },
    { ...chatTask("folder"), location: "directory" },
    { ...chatTask("moved"), wasChat: true },
    { ...chatTask("stopped"), toolExited: true },
  ];
  next: string | null = null;
  change() {
    const rev = String(++this.rev);
    const sub = this.sent.findLast((item) => item.topic === "workflows.changed");
    if (!sub) throw new Error("missing workflow subscription");
    this.deliver({ type: "event", subId: sub.id, rev, payload: { id: this.run.id, rev } });
  }
  override send(frame: Uint8Array) {
    super.send(frame);
    const { method, params, id } = this.sent.at(-1)!;
    if (typeof method !== "string" || this.hold.has(method)) return;
    const { run, definition } = this;
    const { name, version } = definition;
    const rev = String(this.rev);
    let result: unknown;
    switch (method) {
      case "workflows.grants": {
        const { task, runId } = params as { task: string | null; runId: string | null };
        result = {
          rev,
          next: this.grantsNext,
          items: this.grants.filter(
            (g) =>
              (!runId || g.runId === runId) &&
              (!task || (g.request.scope.type === "task" && g.request.scope.task === task)),
          ),
        };
        break;
      }
      case "workflows.automation_status":
        result = { rev, active: this.grants.filter((g) => g.phase === "armed").length, executing: 0, uncertain: 0 };
        break;
      case "workflows.list":
        result = {
          definitions: [{ id: definition.id, name, version }],
          runs: [
            {
              id: run.id,
              change: run.change,
              definition: { id: run.definition.id, name: run.definition.name, version: run.definition.version },
              state: run.state,
              awaiting: run.steps.filter((p) => p.state === "awaiting").length,
              updatedMs: run.updatedMs,
            },
          ],
          rev,
          next: this.next,
        } satisfies WorkflowList;
        break;
      case "workflows.definition":
        result = definition;
        break;
      case "workflows.revision":
        result = { ...definition, version: 1, name: "초기 검토" };
        break;
      case "workflows.preview":
        result = { definition, expect: "sealed", bindings: run.bindings };
        break;
      case "workflows.save": {
        const input = params as WorkflowDefinition;
        this.definition = { ...input, version: input.version + 1 };
        this.rev++;
        result = this.definition;
        break;
      }
      case "workflows.run":
        result = run;
        break;
      case "workflows.pause":
      case "workflows.resume":
      case "workflows.cancel":
      case "workflows.confirm": {
        this.rev++;
        const { approve, step } = params as { approve?: boolean; step?: string };
        const row = run.steps.find((p) => p.step === step);
        if (row) row.state = approve ? "success" : "failure";
        run.change++;
        if (method === "workflows.pause") run.state = "paused";
        if (method === "workflows.resume") run.state = "active";
        if (method === "workflows.cancel") run.state = "cancelled";
        result = run;
        break;
      }
      case "projects.list":
        result = { rev, items: projects };
        break;
      case "agents.profiles":
        result = { items: profiles };
        break;
      case "agents.list":
        result = { rev, items: this.tasks, inbox: [] };
        break;
      case "runtime.runs":
        result = { rev, items: this.runs };
        break;
      default:
        return;
    }
    queueMicrotask(() => this.deliver({ type: "response", id, result }));
  }
}
