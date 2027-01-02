import { hashKey, type QueryKey } from "@tanstack/react-query";
import type { AgentTask, AutomationQuery, WorkflowRun } from "../../rpc/gen/rpc";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { isInvalidationPending } from "../../rpc/revisions";
import { useDeleted } from "../agents/history/deleted";
import { ownerProject } from "../agents/model";
import { liveRun } from "../runs/runPresentation";
import { type AutomationDraft, eligibleChat, isDirect } from "./automation";
import { completeRun } from "./model";

export const grantQuery = (
  runId: string | null,
  task: string | null = null,
  before: string | null = null,
): AutomationQuery => ({ runId, task, before });
const reads = { refetchOnMount: "always", refetchOnWindowFocus: "always", staleTime: 0 } as const;
const taskParams = { includeClosedHours: 24 };

function identity(task?: AgentTask) {
  if (!task) return null;
  return [
    task.id,
    task.title,
    task.projectId,
    task.profile,
    task.workdir,
    task.branch,
    task.createdMs,
    task.state,
    task.chat,
    task.activitySeq,
    task.delegatedBy,
  ];
}

export function useAutomationData(
  run: WorkflowRun | undefined,
  input: AutomationDraft,
  history: { global: boolean; before: string | null },
) {
  const { client, qc, state, generation } = useRpcSession();
  const removed = useDeleted();
  const { task, trigger } = input;
  const current = grantQuery(run?.id ?? null, run ? null : task || null);
  const filter = history.global ? grantQuery(null) : current;
  const page = { ...filter, before: history.before };
  const status = useRpcQuery("workflows.automation_status", {}, reads);
  const scoped = useRpcQuery("workflows.grants", current, reads);
  const separate = !!history.before || (history.global && !!(run || task));
  const other = useRpcQuery("workflows.grants", page, { ...reads, enabled: separate });
  const grants = separate ? other : scoped;
  const runKey = { id: run?.id ?? "" };
  const latest = useRpcQuery("workflows.run", runKey, { ...reads, enabled: !!run });
  const chats = useRpcQuery("agents.list", taskParams, { ...reads, enabled: !run });
  const all = (chats.data?.items ?? []).filter((t) => !removed.has(t.id));
  const targets = all.filter((t) => eligibleChat(t, true));
  const target = targets.find((t) => t.id === task);
  const projectId = target ? ownerProject(target) : undefined;
  const sources = all.filter((t) => {
    if (!target || t.id === task) return false;
    if (trigger.type === "delegation")
      return t.delegatedBy === task && t.closedMs === null && t.mode === "chat" && !t.imported && !t.wasChat;
    return (
      eligibleChat(t, false) &&
      ownerProject(t) === projectId &&
      t.state === "running" &&
      !t.toolExited &&
      t.closedMs === null &&
      t.chat?.process === "on" &&
      t.chat.waiting === 0 &&
      !t.chat.unknown
    );
  });
  const sourceId = trigger.type === "prerequisite" ? trigger.task : trigger.type === "delegation" ? trigger.child : "";
  const source = sources.find((t) => t.id === sourceId);
  const check = !run && trigger.type === "check";
  const runParams = { projectId: projectId ?? null, limit: 100 };
  const runs = useRpcQuery("runtime.runs", runParams, { ...reads, enabled: check && !!projectId });
  const choices = (runs.data?.items ?? []).filter(
    (r) =>
      r.projectId === projectId &&
      !r.windows &&
      (r.kind === "task" || r.kind === "agentTest") &&
      r.attemptId &&
      liveRun(r),
  );
  const selected = check ? choices.find((r) => r.id === trigger.runId) : undefined;
  const evidenceKey = { runId: selected?.id ?? "" };
  const proof = useRpcQuery("runtime.evidence", evidenceKey, { ...reads, enabled: !!selected });
  const verified =
    !!selected &&
    proof.data?.before &&
    proof.data.run.id === selected.id &&
    proof.data.run.attemptId === selected.attemptId &&
    proof.data.run.projectId === projectId &&
    proof.data.run.defId === selected.defId &&
    liveRun(proof.data.run);

  useTopicInvalidation("workflows.changed", [
    ["workflows.grants"],
    ["workflows.automation_status"],
    ["workflows.run"],
    ["workflows.list"],
  ]);
  useTopicInvalidation("agents.changed", [["agents.list", taskParams]], () => !run);
  useTopicInvalidation(
    "runtime.changed",
    [
      ["runtime.runs", runParams],
      ["runtime.evidence", evidenceKey],
    ],
    (event) => check && event.projectId === projectId,
  );

  const grant = scoped.data?.items.find((g) =>
    run ? g.runId === run.id : g.request.scope.type === "task" && g.request.scope.task === task && g.phase === "armed",
  );
  const snapshot = run && latest.data?.id === run.id && completeRun(latest.data) ? latest.data : undefined;
  const changed = !!run && !!latest.data && (!snapshot || hashKey([snapshot]) !== hashKey([run]));
  const focusError = run ? latest.error : chats.error || (check && (runs.error || (selected && proof.error)));
  const listingError = status.error || scoped.error || grants.error;
  const stable =
    state === "ready" &&
    !listingError &&
    !!grants.data &&
    !!scoped.data &&
    !!status.data &&
    !grants.isFetching &&
    !scoped.isFetching &&
    !status.isFetching;
  const ready =
    stable &&
    !focusError &&
    !changed &&
    !grant &&
    (run
      ? !isDirect(run, grant) && !!snapshot && !latest.isFetching
      : !!target &&
        !chats.isFetching &&
        (!sourceId || !!source) &&
        (!check || (!!verified && !runs.isFetching && !proof.isFetching)));
  const stamp = hashKey([
    client.welcomeCount,
    generation,
    status.data?.rev,
    scoped.data?.rev,
    grants.data?.rev,
    page,
    run?.id,
    snapshot?.change,
    identity(target),
    identity(source),
    selected?.id,
    selected?.attemptId,
    proof.data?.before,
  ]);
  // Guard both the UI result and the synchronous interval before a notification renders.
  function fresh(forReview: boolean) {
    const views: [QueryKey, unknown][] = [
      [["workflows.automation_status", {}], status.data],
      [["workflows.grants", current], scoped.data],
      [["workflows.grants", page], grants.data],
    ];
    if (forReview) {
      if (run) views.push([["workflows.run", runKey], latest.data]);
      else views.push([["agents.list", taskParams], chats.data]);
      if (check) views.push([["runtime.runs", runParams], runs.data], [["runtime.evidence", evidenceKey], proof.data]);
    }
    return (
      (forReview ? ready : stable) &&
      client.state === "ready" &&
      views.every(([key, value]) => {
        const s = qc.getQueryState(key);
        return (
          s?.data === value &&
          s?.status === "success" &&
          s.fetchStatus === "idle" &&
          !s.isInvalidated &&
          !isInvalidationPending(qc, key)
        );
      })
    );
  }
  const refresh = () => {
    for (const method of ["workflows.automation_status", "workflows.grants", "workflows.run", "workflows.list"])
      void qc.invalidateQueries({ queryKey: [method] });
    if (!run) void qc.invalidateQueries({ queryKey: ["agents.list", taskParams] });
    if (check) {
      void qc.invalidateQueries({ queryKey: ["runtime.runs", runParams] });
      if (selected) void qc.invalidateQueries({ queryKey: ["runtime.evidence", evidenceKey] });
    }
  };
  return {
    client,
    online: state === "ready",
    stable,
    ready,
    stamp,
    fresh,
    refresh,
    focusError,
    listingError,
    changed,
    snapshot,
    status: status.data,
    grants: grants.data,
    grant,
    all,
    target,
    targets,
    sources,
    source,
    choices,
    selected,
    verified,
    checking: !!selected && proof.isFetching,
  };
}

export type AutomationData = ReturnType<typeof useAutomationData>;
