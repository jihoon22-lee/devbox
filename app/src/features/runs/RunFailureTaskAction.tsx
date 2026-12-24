import { useEffect, useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import type { Run } from "../../rpc/gen/rpc";
import { localizedError, messageText } from "../../rpc/messages";
import { useRpc } from "../../rpc/RpcProvider";
import { Button, Menu } from "../../ui";
import { useAgentSummary } from "../agents/AgentData";
import { useDrafts } from "../agents/detail/drafts";
import { readFailureLogs } from "../agents/detail/failureLogs";
import { ownerProject } from "../agents/model";
import { useAgentsUi } from "../agents/ui";
import { ownerOf, projectOf } from "./owner";
import s from "./RunsPage.module.css";
import { resultLabel } from "./runPresentation";

// What the failure was, never the definition's command: the masked log tail below it says the rest.
const summary = (run: Run) =>
  `실행 ${run.defId}이(가) 실패했습니다(${resultLabel(run)}, 실행 ID ${run.id}). 아래 가려진 실행 로그 끝을 보고 원인을 고쳐 주세요.\n`;
// Called only when the user's read was not aborted, so a cancel here is the read's own time limit: the daemon's
// answer to the cancel sent when it ran out, or the limit tripping between pages.
function reason(error: unknown) {
  if (
    (error instanceof RpcError && error.code === "cancelled") ||
    (error instanceof DOMException && error.name === "TimeoutError")
  )
    return "실행 로그를 제한 시간 안에 읽지 못했습니다. 다시 시도해 주세요.";
  if (error instanceof RpcError) return messageText(error.code, error.detail, error.diagnosticId);
  return localizedError(error, "실행 로그를 읽지 못했습니다.");
}
/**
 * [에이전트로 고치기]: opens the new task form with the failed run's summary and log tail. Nothing starts until [시작].
 * Also lets the user append the masked failure log as a draft on an open agent task in the same project (never auto-sent).
 */
export function RunFailureTaskAction({ run, onOpenAgent }: { run: Run; onOpenAgent?: (agentId: string) => void }) {
  const client = useRpc();
  const agents = useAgentSummary();
  const reading = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string>();
  useEffect(
    () => () => {
      reading.current?.abort();
      // The aborted read's own `finally` then leaves this unmounted component alone.
      reading.current = null;
    },
    [],
  );
  const projectId = projectOf(ownerOf(run));
  const openTasks = (agents?.tasks ?? []).filter((task) => ownerProject(task) === projectId && task.state !== "closed");
  const titleCounts = new Map<string, number>();
  for (const task of openTasks) titleCounts.set(task.title, (titleCounts.get(task.title) ?? 0) + 1);
  const readDraft = async (deliver: (prompt: string) => void) => {
    if (reading.current) return;
    const controller = new AbortController();
    reading.current = controller;
    setBusy(true);
    setProblem(undefined);
    try {
      const prompt = await readFailureLogs(client, run.id, controller.signal, summary(run));
      // The guard against a late reply is the page's per-run key plus the abort on unmount: a cancel only asks the
      // daemon to stop, so the read of a run no longer shown can still complete here.
      if (controller.signal.aborted) return;
      deliver(prompt);
    } catch (error) {
      if (!controller.signal.aborted) setProblem(reason(error));
    } finally {
      if (reading.current === controller) {
        reading.current = null;
        setBusy(false);
      }
    }
  };
  const draftNew = () =>
    readDraft((prompt) =>
      useAgentsUi.getState().setCreating(true, {
        title: `Fix failed run ${run.defId}`,
        kind: "worktree",
        projectId,
        prompt,
      }),
    );
  const appendToTask = (agentId: string) =>
    readDraft((prompt) => {
      useDrafts.getState().append(agentId, prompt);
      onOpenAgent?.(agentId);
    });
  // An agent task starts in a project.
  if (projectId === undefined) return null;
  return (
    <div className={s.actions}>
      <Button size="sm" disabled={busy} onClick={() => void draftNew()}>
        에이전트로 고치기
      </Button>
      {openTasks.length > 0 && (
        <Menu
          trigger={
            <Button size="sm" disabled={busy}>
              진행 중 작업에 초안 붙이기 ▾
            </Button>
          }
          items={openTasks.map((task) => ({
            label: (titleCounts.get(task.title) ?? 0) > 1 ? `${task.title} · ${task.id.slice(0, 6)}` : task.title,
            onSelect: () => void appendToTask(task.id),
          }))}
        />
      )}
      {problem && <span role="alert">{problem}</span>}
    </div>
  );
}
