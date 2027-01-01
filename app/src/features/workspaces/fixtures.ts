import type { WorkspaceCheck, WorkspaceIssue, WorkspaceMember, WorkspaceStatus } from "../../rpc/gen/rpc";
import { profiles, task } from "../agents/test-fixtures";
import { ProjectWire, projects } from "../projects/test-wire";
import { emptyTrustConfig, trustPreview } from "../projects/trust-fixtures";

export const workspaceId = "c3681e7c-0f14-44c5-8f65-1b7279201377";
export function snapshot(version = 1, linked = false, issue: WorkspaceIssue | null = null): WorkspaceStatus {
  const members: WorkspaceMember[] = projects.map(({ id }) => ({
    projectId: id,
    role: id === "a" ? "서버" : "화면",
    baseBranch: "main",
    profile: "claude",
    mode: "cli",
    task: linked && id === "a" ? "t1" : null,
    issue: id === "b" ? issue : null,
    request: id === "b" && issue ? "recorded" : null,
  }));
  const checks: WorkspaceCheck[] = projects.map(({ id, name, path }) => ({
    projectId: id,
    name,
    path,
    baseOid: id.repeat(40),
    configDigest: "digest-first",
    command: "claude",
    setupCount: 1,
    copyCount: 1,
    task: linked && id === "a" ? "t1" : null,
    workdir: linked && id === "a" ? "/fixture/worktree" : null,
    branch: linked && id === "a" ? "agent/t1" : null,
    state: linked && id === "a" ? "idle" : null,
    issue: id === "b" ? issue : null,
  }));
  return {
    workspace: { id: workspaceId, name: "연동", version, updatedMs: version, plan: [], members },
    members: checks,
    expect: "preview-" + version,
    rev: String(version),
  };
}

export class WorkspaceWire extends ProjectWire {
  status = snapshot();
  trusted = true;
  configDigest = "digest-first";
  copy = "src/env";
  holdStatus = false;
  removed = false;
  projects = projects;
  taskList = [
    task("t1", "idle"),
    { ...task("elsewhere"), projectId: "b" },
    { ...task("directory"), location: "directory" },
    { ...task("other-base"), baseBranch: "dev" },
  ];
  change(status: WorkspaceStatus) {
    this.status = status;
    const { id, version } = status.workspace;
    const sub = this.sent.findLast((item) => item.topic === "workspaces.changed");
    if (!sub) throw new Error("workspace subscription missing");
    this.deliver({ type: "event", subId: sub.id, rev: status.rev, payload: { id, version, rev: status.rev } });
  }
  override send(frame: Uint8Array) {
    super.send(frame);
    const { method, id, params } = this.sent.at(-1)!;
    const { workspace, rev } = this.status;
    const { version, name, updatedMs } = workspace;
    let result: unknown;
    switch (method) {
      case "workspaces.list":
        result = {
          rev,
          items: this.removed ? [] : [{ id: workspace.id, version, name, count: workspace.members.length, updatedMs }],
        };
        break;
      case "workspaces.status":
        if (this.holdStatus) return;
        result = this.status;
        break;
      case "projects.list":
        result = { rev: "1", items: this.projects };
        break;
      case "agents.profiles":
        result = { items: profiles };
        break;
      case "agents.list":
        result = { rev: "1", items: this.taskList, inbox: [] };
        break;
      case "projects.trust_preview": {
        const p = this.projects.find(
          (p) => typeof params === "object" && params && "id" in params && p.id === params.id,
        )!;
        result = trustPreview(p.id, {
          digest: this.configDigest,
          approved: this.trusted,
          requiresApproval: !this.trusted,
          status: this.trusted ? "approved" : "approval_required",
          canonicalPath: p.path,
          projectName: p.name,
          executionDirectories: [p.path + "-agents/new"],
          config: {
            ...emptyTrustConfig,
            agent: { ...emptyTrustConfig.agent, setup: ["echo HIDDEN"], copy: [this.copy] },
          },
        });
        break;
      }
      case "secrets.mask": {
        const text = typeof params === "object" && params && "text" in params ? String(params.text) : "";
        result = { text: text.replaceAll("HIDDEN", "***"), count: text.includes("HIDDEN") ? 1 : 0 };
        break;
      }
      case "runtime.runs":
        result = { rev: "1", items: [] };
        break;
      default:
        return;
    }
    queueMicrotask(() => this.deliver({ type: "response", id, result }));
  }
}
