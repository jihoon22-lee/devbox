import { useEffect, useRef, useState } from "react";
import { create } from "zustand";
import { RpcError } from "../../../rpc/client";
import { localizedError, messageText } from "../../../rpc/messages";
import { useRpcMutation, useRpcQuery, useTopicInvalidation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, EmptyState, Tooltip } from "../../../ui";
import { deferredScreen } from "../../../ui/deferredScreen";
import { useKept } from "../../../workbench/kept";
import { useProjectTrust } from "../../projects/useProjectTrust";
import { CheckEvidence } from "../../runs/CheckEvidence";
import { useLogLocationOpener } from "../../runs/openLogLocation";
import { resultLabel } from "../../runs/runPresentation";
import { type AgentTask, isChat, ownerProject } from "../model";
import s from "./Detail.module.css";
import { useAgentResult } from "./data";
import { markSending, useDrafts, useSending } from "./drafts";
import { readFailureLogs } from "./failureLogs";
import { QueryError } from "./QueryError";

const LogView = deferredScreen("로그", async () => (await import("../../runs/LogView")).LogView);

export const useAgentRuns = create<{
  runs: Record<string, string>;
  set: (id: string, runId: string) => void;
}>((set, get) => ({
  runs: {},
  set: (id, runId) => set({ runs: { ...get().runs, [id]: runId } }),
}));
const logsKey = (task: string, run: string) => `logs:${task}:${run}`;

export function RunTab({
  task,
  onInstruct,
}: {
  task: AgentTask;
  /** Goes to where the next instruction is written. */
  onInstruct?: () => void;
}) {
  // A conversation gets the log in its draft: the user sends it, also while an answer is made.
  const chat = isChat(task);
  const selected = useAgentRuns((state) => state.runs[task.id]);
  const test = useRpcMutation("agents.test");
  const send = useRpcMutation("agents.send");
  const updateAgent = useAgentResult();
  const trust = useProjectTrust(`${task.id}:${task.projectId}:${task.state}`);
  const pending = useRef(false);
  const sending = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState<string | null>(null);
  // Kept by the pane, so that the same log is not sent twice after a look at another tab.
  const [sent, setSent] = useKept<string | null>("run.sent", null);
  const { client, state } = useRpcSession();
  const openLocation = useLogLocationOpener(client, "vscode");
  // Tests are the project's: without one there is nothing to read or run.
  const owner = ownerProject(task);
  const listed = { projectId: owner ?? "", agentId: task.id, limit: 20 };
  const config = useRpcQuery("projects.config", { id: owner ?? "" }, { enabled: !!owner });
  const runs = useRpcQuery("runtime.runs", listed, { enabled: !!owner });
  const history = runs.data?.items ?? [];
  const id = selected ?? history[0]?.id;
  const onItsWay = useSending((state) => !!id && !!state.keys[logsKey(task.id, id)]);
  const detail = useRpcQuery("runtime.get", { runId: id ?? "" }, { enabled: !!id });
  useTopicInvalidation("runtime.changed", [
    ["runtime.runs", listed],
    // Switching the selection keeps the subscription and its history query live.
    ["runtime.get"],
  ]);
  const lifetime = `${task.id}:${task.state === "closed"}:${id ?? ""}`;
  useEffect(() => {
    void lifetime;
    sending.current?.abort();
    sending.current = null;
    setBusy(false);
    setFeedback(null);
    return () => sending.current?.abort();
  }, [lifetime]);
  const hasTest = !!config.data?.config.agent.test && !config.data.error;
  const run = async () => {
    if (pending.current || !owner || task.state === "closed") return;
    pending.current = true;
    try {
      if (
        !(await trust.ensure({
          id: owner,
          operation: "test",
          agentId: task.id,
          worktrees: [],
          worktree: null,
        }))
      )
        return;
      const result = await test.mutateAsync({ id: task.id });
      useAgentRuns.getState().set(task.id, result.runId);
    } catch {
      /* Typed error remains visible; ambiguous retries preserve request identity. */
    } finally {
      pending.current = false;
    }
  };
  const sendLogs = async () => {
    if (!id || task.state === "closed" || sending.current) return;
    // Text sent while a terminal task waits could answer its approval prompt, as in the composer.
    if (!chat && (task.state === "waiting" || sent === id)) return;
    const key = logsKey(task.id, id);
    if (useSending.getState().keys[key]) return;
    markSending(key, true);
    const controller = new AbortController();
    sending.current = controller;
    setBusy(true);
    setFeedback(null);
    try {
      const text = await readFailureLogs(client, id, controller.signal);
      controller.signal.throwIfAborted();
      if (chat) {
        useDrafts.getState().appendOnce(task.id, text);
        onInstruct?.();
      } else {
        updateAgent(await send.mutateAsync({ id: task.id, text }));
        setSent(id);
        setFeedback("실패 로그를 보냈습니다.");
      }
    } catch (error) {
      // Before the abort check: the log may have arrived also when this screen has gone.
      if (error instanceof RpcError && error.code === "agents.delivery_unknown") setSent(id);
      if (controller.signal.aborted) return;
      if (error instanceof RpcError) {
        setFeedback(messageText(error.code, error.detail, error.diagnosticId));
      } else setFeedback(localizedError(error, `실패 로그를 ${chat ? "넣지" : "보내지"} 못했습니다.`));
    } finally {
      markSending(key, false);
      if (sending.current === controller) {
        sending.current = null;
        setBusy(false);
      }
    }
  };
  const button = task.state !== "closed" && (
    <Tooltip content={hasTest ? "설정한 테스트를 실행합니다" : ".devbox/devbox.toml의 [agent] test를 설정하세요"}>
      <span>
        <Button
          disabled={!hasTest || state !== "ready" || test.isPending || trust.pending || busy}
          onClick={() => void run()}
        >
          {id ? "새 테스트 실행" : "테스트 실행"}
        </Button>
      </span>
    </Tooltip>
  );
  if (!owner) return <EmptyState title={messageText("agents.not_in_project")} />;
  return (
    <div className={s.runTab}>
      {trust.dialog}
      {trust.notice && <p role="alert">{trust.notice}</p>}
      <QueryError query={config} />
      <QueryError query={runs} />
      {test.error && <p role="alert">{messageText(test.error.code, test.error.detail, test.error.diagnosticId)}</p>}
      {id ? (
        <>
          <div className={s.runHeader}>
            <p>
              실행 ID {id} · {detail.data ? resultLabel(detail.data.run) : "실행 확인 중"}
            </p>
            {history.length > 1 && (
              <select
                className={s.runSelect}
                aria-label="테스트 실행 기록"
                value={id}
                onChange={(event) => useAgentRuns.getState().set(task.id, event.target.value)}
              >
                {!history.some((item) => item.id === id) && <option value={id}>{id}</option>}
                {history.map((item) => (
                  <option key={item.id} value={item.id}>
                    {new Date(item.startedMs).toLocaleTimeString("ko")} · {resultLabel(item)}
                  </option>
                ))}
              </select>
            )}
          </div>
          <QueryError query={detail} />
          {detail.data?.run.id === id && (
            <CheckEvidence
              key={id}
              run={detail.data.run}
              cwd={detail.data.cwd}
              readOnly={task.state === "closed"}
              onRetry={(next) => useAgentRuns.getState().set(task.id, next.id)}
            />
          )}
          {button}
          {detail.data?.run.state === "failed" && task.state !== "closed" && (
            <Button
              disabled={
                state !== "ready" ||
                busy ||
                onItsWay ||
                test.isPending ||
                (!chat && (sent === id || task.state === "waiting"))
              }
              onClick={() => void sendLogs()}
            >
              {chat ? "실패 로그를 지시에 넣기" : "에이전트에게 실패 로그 보내기"}
            </Button>
          )}
          {feedback && <p role="status">{feedback}</p>}
          <div className={s.runLogs}>
            <LogView
              sources={[{ kind: "run", runId: id }]}
              owner={{ kind: "project", id: owner }}
              onOpenLocation={openLocation}
            />
          </div>
        </>
      ) : (
        <EmptyState title="아직 테스트를 실행하지 않았습니다" action={button} />
      )}
    </div>
  );
}
