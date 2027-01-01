import type { RpcClient } from "../../../rpc/client";
import type { Run } from "../../../rpc/gen/rpc";
import { reviewSources } from "../context/sources";
import { type AgentTask, isChat } from "../model";
import { type Choices, MAX_SOURCES, project, RecordProblem, RUN_LIMIT, scopedRuns } from "./model";

function recentRuns(client: RpcClient, task: AgentTask, signal: AbortSignal) {
  return client
    .call("runtime.runs", { projectId: project(task), agentId: task.id, limit: RUN_LIMIT }, { signal })
    .then(({ items }) => scopedRuns(task, items));
}

type Latest = { answer?: number; user?: number };

async function latest(client: RpcClient, task: AgentTask, signal: AbortSignal): Promise<Latest> {
  if (!isChat(task) && !task.wasChat) return {};
  const page = await client.call("agents.outline", { id: task.id, before: null }, { signal });
  return {
    answer: page.rows.find((row) => row.kind === "answer")?.position,
    user: page.rows.find((row) => row.kind === "user")?.position,
  };
}

/** No transcript, excerpts or run output in the chooser. Discard even the outline's short labels. */
export async function menuFor(client: RpcClient, task: AgentTask, signal: AbortSignal, recipe: boolean) {
  const [outline, runs, bundles, workflows] = await Promise.all([
    latest(client, task, signal).catch(() => null),
    recentRuns(client, task, signal).catch(() => null),
    client.call("agents.bundles", {}, { signal }).catch(() => null),
    recipe ? client.call("workflows.list", { task: task.id, before: null }, { signal }).catch(() => null) : null,
  ]);
  return {
    answer: outline?.answer,
    user: outline?.user,
    runs: runs ?? [],
    bundles: (bundles?.items ?? []).filter((item) => item.projectId === task.projectId && item.count > 0),
    workflows: workflows?.runs ?? [],
    nextWorkflow: workflows?.next ?? null,
    missing: !outline || !runs || !bundles || (recipe && !workflows),
  };
}
export type Menu = Awaited<ReturnType<typeof menuFor>>;

async function textAt(
  client: RpcClient,
  id: string,
  position: number | undefined,
  kind: "user" | "answer",
  signal: AbortSignal,
) {
  if (position) {
    const page = await client.call("agents.timeline", { id, before: position + 1, limit: 1 }, { signal });
    const item = page.items[0];
    if (
      page.items.length === 1 &&
      item?.position === position &&
      !item.open &&
      item.afterPart === undefined &&
      item.body.kind === kind &&
      item.body.text.trim()
    ) {
      return { text: item.body.text, turn: item.turn, change: page.change };
    }
  }
  throw new RecordProblem("응답 중이거나 선택한 글을 찾을 수 없습니다. 해당 항목을 빼거나 대화를 다시 확인하세요.");
}

export const lastInstruction = (task: AgentTask) =>
  task.followUps.findLast((row) => row.delivery === "delivered" || row.delivery === undefined);

export async function selectedText(client: RpcClient, task: AgentTask, chosen: Choices, signal: AbortSignal) {
  const { instruction, answer } = chosen;
  const rows: Latest = answer || instruction === "user" ? await latest(client, task, signal) : {};
  const prompt =
    instruction === "prompt"
      ? task.prompt
      : instruction === "user"
        ? (await textAt(client, task.id, rows.user, "user", signal)).text
        : instruction === "followUp"
          ? lastInstruction(task)?.text
          : "";
  if (instruction !== "none" && !prompt?.trim()) throw new RecordProblem("선택한 지시를 찾을 수 없습니다.");
  const result = answer ? await textAt(client, task.id, rows.answer, "answer", signal) : undefined;
  return { prompt: prompt ?? "", result, rows };
}

export async function selectedSources(client: RpcClient, task: AgentTask, { bundle }: Choices, signal: AbortSignal) {
  if (!bundle) return [];
  if (bundle.count > MAX_SOURCES) throw new RecordProblem(`자료는 ${MAX_SOURCES}개까지 선택할 수 있습니다.`);
  const saved = await client.call("agents.bundle", { id: bundle.id }, { signal });
  if (
    saved.projectId !== task.projectId ||
    saved.id !== bundle.id ||
    saved.version !== bundle.version ||
    saved.sources.length !== bundle.count
  ) {
    throw new RecordProblem("참고 자료 묶음이 바뀌었습니다. 목록을 다시 읽고 선택하세요.");
  }
  signal.throwIfAborted();
  const checked = await reviewSources(client, saved.sources, signal);
  if (checked.length !== saved.sources.length) throw new RecordProblem("참고 자료를 모두 확인하지 못했습니다.");
  return checked;
}

const sameRun = (a: Run, b: Run) =>
  a.id === b.id &&
  a.projectId === b.projectId &&
  a.agentId === b.agentId &&
  a.startedMs === b.startedMs &&
  a.attemptId === b.attemptId &&
  a.defId === b.defId &&
  a.kind === b.kind;

export async function selectedRun(client: RpcClient, task: AgentTask, chosen: Choices, signal: AbortSignal) {
  if (!chosen.run) return;
  const runs = await recentRuns(client, task, signal);
  const run = runs.find((entry) => sameRun(entry, chosen.run!));
  const changed = new RecordProblem("실행이 바뀌었습니다. 목록을 다시 읽고 선택하세요.");
  if (!run) throw changed;
  if (!chosen.evidence && !chosen.failures) return { run, runs };
  if (run.kind === "service") throw changed;
  const proof = await client.call("runtime.evidence", { runId: run.id }, { signal });
  if (!sameRun(proof.run, run) || proof.run.state !== run.state) throw changed;
  return { run: proof.run, runs, proof };
}
