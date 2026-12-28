import { useEffect, useState } from "react";
import type { RpcClient, RpcError } from "../../rpc/client";
import { messageText } from "../../rpc/messages";
import { useRpcSession } from "../../rpc/RpcProvider";
import { readRuntimeList } from "../../rpc/runtimePages";
import { Banner, Button } from "../../ui";
import { containerActions, containerStateLabel } from "./dockerText";
import { ownedBy } from "./owner";
import { liveRun, resultLabel, runStateLabel } from "./runPresentation";
import type { RunAction } from "./runRequests";

type Status = { text: string; canChoose: boolean };
const labels = { start: "시작", stop: "중지", restart: "재시작", remove: "정의 삭제" };

/** Read the original target directly. A stale row, a different scope or a joined fetch cannot confirm it. */
async function currentStatus(client: RpcClient, action: RunAction, signal: AbortSignal): Promise<Status | undefined> {
  if (action.kind === "stop") {
    const { run } = await client.call("runtime.get", { runId: action.runId }, { signal });
    if (run.id !== action.runId) return;
    return { text: `‘${run.defId}’ 중지 · 실행 ID ${run.id} · ${runStateLabel[run.state]}`, canChoose: liveRun(run) };
  }
  if (action.kind === "container") {
    const { params } = action;
    const list = await client.call("runtime.containers", {}, { signal });
    if (!list.available) return;
    const row = list.items.find((item) => item.id === action.shownId);
    if (!row) return { text: "목록에 이 컨테이너가 없습니다.", canChoose: false };
    return {
      text: `‘${row.name}’ ${labels[params.action]} · ${containerStateLabel(row.state)}`,
      canChoose: containerActions(row.state)[params.action],
    };
  }
  const { owner, id } = action;
  const list = await readRuntimeList(client, { ...ownedBy(owner), cursor: null }, signal);
  const target = `${owner.kind === "personal" ? "개인" : owner.id} · ‘${id}’ ${labels[action.kind]}`;
  if (!list.defs.some((row) => row.def.id === id)) return { text: `${target} · 정의 없음`, canChoose: false };
  const run = list.runs.find((item) => item.defId === id);
  return {
    text: `${target} · ${action.kind === "remove" ? "정의 있음" : resultLabel(run)}`,
    canChoose: action.kind === "restart" ? run?.id === action.runId : action.kind === "remove" || !liveRun(run),
  };
}

export function RunActionRecovery({ action, error, onNew }: { action: RunAction; error: RpcError; onNew(): void }) {
  const { client, state } = useRpcSession();
  const welcome = client.welcomeCount;
  const [retry, setRetry] = useState(0);
  const [answer, setAnswer] = useState<{ action: RunAction; welcome: number; retry: number; status?: Status }>();
  useEffect(() => {
    if (state !== "ready") return;
    const abort = new AbortController();
    const limit = setTimeout(() => {
      abort.abort();
      setAnswer({ action, welcome, retry });
    }, 5_000);
    const finish = (status?: Status) => {
      clearTimeout(limit);
      if (!abort.signal.aborted) setAnswer({ action, welcome, retry, status });
    };
    void currentStatus(client, action, abort.signal).then(finish, () => finish());
    return () => {
      clearTimeout(limit);
      abort.abort();
    };
  }, [client, action, state, welcome, retry]);
  const checked =
    answer?.action === action && answer.welcome === welcome && answer.retry === retry ? answer : undefined;
  const status =
    state !== "ready"
      ? "다시 연결되면 상태를 확인합니다."
      : !checked
        ? "현재 상태 확인 중…"
        : (checked.status?.text ?? "현재 상태를 읽지 못했습니다.");
  return (
    <Banner tone="danger">
      {messageText(error.code, error.detail, error.diagnosticId)} {status}{" "}
      {state === "ready" &&
        checked &&
        (checked.status?.canChoose ? (
          <Button
            size="sm"
            onClick={() => {
              if (client.state === "ready" && client.welcomeCount === welcome) onNew();
            }}
          >
            새 요청으로 전환
          </Button>
        ) : (
          <Button size="sm" onClick={() => setRetry((count) => count + 1)}>
            상태 다시 확인
          </Button>
        ))}
    </Banner>
  );
}
