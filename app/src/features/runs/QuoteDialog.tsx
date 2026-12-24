import { useEffect, useState } from "react";
import { RpcError } from "../../rpc/client";
import type { LogQuote } from "../../rpc/gen/rpc";
import { messageFor } from "../../rpc/messages";
import { useRpc } from "../../rpc/RpcProvider";
import { Button, Dialog, useToasts } from "../../ui";
import { openTarget } from "../../workbench/open";
import { useAgentSummary } from "../agents/AgentData";
import { QueryError } from "../agents/detail/QueryError";
import { addQuote } from "../agents/detail/quotes";
import { ownerProject } from "../agents/model";
import { shownText, shownTime } from "./LogBody";
import s from "./LogView.module.css";
import { type PickedLog, sourceTitles } from "./logSelection";

const REFUSED = {
  closed: "그사이 닫힌 에이전트 작업입니다. 다른 에이전트 작업을 선택해 주세요.",
  tooLong: "초안이 너무 깁니다. 초안을 줄인 뒤 다시 붙여 주세요.",
};

/** The daemon's masked text of the lines. The lines themselves are never shown here. */
function useQuote(picked: PickedLog) {
  const client = useRpc();
  // The lines as they were when the dialog opened: later lines and picks change nothing.
  const [frozen] = useState(picked);
  const [attempt, setAttempt] = useState(0);
  const [answer, setAnswer] = useState<{ quote?: LogQuote; error?: unknown }>({});
  useEffect(() => {
    void attempt;
    const controller = new AbortController();
    setAnswer({});
    void (async () => {
      try {
        const titles = await sourceTitles(client, frozen.lines);
        if (controller.signal.aborted) return;
        const lines = frozen.lines.map((line) => {
          const time = shownTime(line.ts);
          return {
            source: line.src,
            at: time.date + time.clock + time.zone,
            stream: line.stream,
            text: shownText(line),
          };
        });
        const quote = await client.call(
          "logs.quote",
          { lines, titles, skipped: frozen.skipped },
          { signal: controller.signal },
        );
        if (!controller.signal.aborted) setAnswer({ quote });
      } catch (error) {
        if (!controller.signal.aborted) setAnswer({ error });
      }
    })();
    return () => controller.abort();
  }, [client, frozen, attempt]);
  return { ...answer, retry: () => setAttempt((n) => n + 1) };
}

export function QuoteDialog({
  picked,
  projectId,
  onClose,
}: {
  picked: PickedLog;
  projectId?: string;
  onClose: () => void;
}) {
  const { quote, error, retry } = useQuote(picked);
  const agents = useAgentSummary();
  const [chosen, setChosen] = useState<string>();
  const [refused, setRefused] = useState<keyof typeof REFUSED>();
  const tasks = agents?.tasks ?? [];
  const own = (task: (typeof tasks)[number]) => Number(!!projectId && ownerProject(task) === projectId);
  const open = tasks.filter((task) => task.state !== "closed").sort((a, b) => own(b) - own(a));
  // The first choice holds: a list that changes must not move the paste to another task.
  if (chosen === undefined && open[0]) setChosen(open[0].id);
  const target = tasks.find((task) => task.id === chosen);
  // A task that closed stays in the box until another one is chosen.
  const options = target?.state === "closed" ? [target, ...open] : open;
  const name = (task: (typeof tasks)[number]) =>
    tasks.some((other) => other.id !== task.id && other.state !== "closed" && other.title === task.title)
      ? `${task.title} · ${task.id.slice(0, 6)}`
      : task.title;
  const paste = () => {
    if (!quote || !chosen) return;
    const result = !target || target.state === "closed" ? "closed" : addQuote(chosen, quote.text);
    if (result !== "added") return setRefused(result);
    useToasts.getState().push({
      tone: "ok",
      title: `‘${target!.title}’의 초안에 붙였습니다`,
      action: { label: "열기", run: () => openTarget({ kind: "agent", id: chosen }) },
    });
    onClose();
  };
  const code = error instanceof RpcError ? error.code : undefined;
  const locked = code === "secrets_locked";
  return (
    <Dialog
      open
      onOpenChange={(next) => !next && onClose()}
      title="대화에 인용"
      width={720}
      footer={
        <>
          <Button onClick={onClose}>닫기</Button>
          {quote && (
            <Button variant="primary" disabled={!chosen} onClick={paste}>
              초안에 붙이기
            </Button>
          )}
        </>
      }
    >
      {error !== undefined && (
        <>
          <p role="alert">{code ? messageFor(code).title : "인용할 글을 만들지 못했습니다."}</p>
          {!locked && <Button onClick={retry}>다시 시도</Button>}
        </>
      )}
      {!quote && error === undefined && <p role="status">비밀을 가리는 중…</p>}
      {quote && (
        <>
          {!agents?.list.data ? (
            agents?.list.error ? (
              <QueryError query={agents.list} />
            ) : (
              <p role="status">에이전트 작업을 불러오는 중…</p>
            )
          ) : options.length === 0 ? (
            <p>열린 에이전트 작업이 없습니다. 에이전트 작업을 먼저 시작하세요.</p>
          ) : (
            <label>
              에이전트 작업{" "}
              <select
                value={chosen}
                onChange={(event) => {
                  setChosen(event.target.value);
                  setRefused(undefined);
                }}
              >
                {options.map((task) => (
                  <option key={task.id} value={task.id}>
                    {name(task)}
                  </option>
                ))}
              </select>
            </label>
          )}
          <pre className={s.quote} data-testid="quote-text">
            {quote.text}
          </pre>
          <p>{`줄 ${quote.lines}개 · 가린 곳 ${quote.masked}개`}</p>
          {quote.omitted > 0 && <p>{`앞의 ${quote.omitted}줄을 뺐습니다.`}</p>}
          <p>저장한 비밀 값과 알려진 토큰만 가립니다. 붙이기 전에 글을 확인하세요.</p>
          {refused && <p role="alert">{REFUSED[refused]}</p>}
          <p>보내지 않습니다. 에이전트 작업의 초안 끝에 붙습니다.</p>
        </>
      )}
    </Dialog>
  );
}
