import { useEffect, useState } from "react";
import { RpcError } from "../../rpc/client";
import type { LogQuote } from "../../rpc/gen/rpc";
import { messageFor } from "../../rpc/messages";
import { useRpc } from "../../rpc/RpcProvider";
import { Button, Dialog, useToasts } from "../../ui";
import { openTarget } from "../../workbench/open";
import { useAgentSummary } from "../agents/AgentData";
import { CollectButton } from "../agents/context/ContextButton";
import { capture } from "../agents/context/sources";
import { QueryError } from "../agents/detail/QueryError";
import { addQuote, useQuoteInsertion } from "../agents/detail/quotes";
import { type AgentTask, ownerProject, taskPlace } from "../agents/model";
import { QUOTE_REFUSED } from "../agents/quotes/addQuote";
import { useProjectList } from "../projects/ProjectData";
import { shownText, shownTime } from "./LogBody";
import s from "./LogView.module.css";
import { describeSources, type PickedLog } from "./logSelection";

const REFUSED = {
  closed: "그사이 닫힌 에이전트 작업입니다. 다른 에이전트 작업을 선택해 주세요.",
  tooLong: "초안이 너무 깁니다. 초안을 줄인 뒤 다시 붙여 주세요.",
  storage: QUOTE_REFUSED.storage,
};

/** The daemon's masked text of the lines. The lines themselves are never shown here. */
function useQuote(picked: PickedLog) {
  const client = useRpc();
  // The lines as they were when the dialog opened: later lines and picks change nothing.
  const [frozen] = useState(picked);
  const [attempt, setAttempt] = useState(0);
  const [answer, setAnswer] = useState<{ quote?: LogQuote; error?: unknown }>({});
  /** Set with the titles: the project all the sources belong to, if there is one. */
  const [source, setSource] = useState<{ projectId?: string }>({});
  useEffect(() => {
    void attempt;
    const controller = new AbortController();
    setAnswer({});
    void (async () => {
      try {
        const { titles, projectId } = await describeSources(client, frozen.lines);
        if (controller.signal.aborted) return;
        setSource({ projectId });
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
  return { ...answer, projectId: source.projectId, retry: () => setAttempt((n) => n + 1) };
}

/** The tasks to paste into, the log's project's first, and how the box names them. */
function useTargets(projectId: string | undefined, chosen: string | undefined) {
  const tasks = useAgentSummary()?.tasks ?? [];
  const projects = useProjectList().data?.items;
  const own = (task: AgentTask) => Number(!!projectId && ownerProject(task) === projectId);
  const open = tasks.filter((task) => task.state !== "closed").sort((a, b) => own(b) - own(a));
  const target = tasks.find((task) => task.id === chosen);
  // A task that closed stays in the box until another one is chosen.
  const options = target?.state === "closed" ? [target, ...open] : open;
  const name = (task: AgentTask) => {
    const same = options.filter((other) => other.title === task.title);
    if (same.length < 2) return task.title;
    // Until the projects are read, no place can name them.
    if (!projects) return `${task.title} · ${task.id.slice(0, 6)}`;
    const place = taskPlace(task, projects);
    const places = same.map((other) => taskPlace(other, projects));
    const title = places.some((other) => other !== place) ? `${task.title} · ${place}` : task.title;
    return places.filter((other) => other === place).length > 1 ? `${title} · ${task.id.slice(0, 6)}` : title;
  };
  return { open, target, options, name };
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
  const { quote, error, retry, projectId: sourceProject } = useQuote(picked);
  const agents = useAgentSummary();
  const [chosen, setChosen] = useState<string>();
  const [refused, setRefused] = useState<keyof typeof REFUSED>();
  const { open, target, options, name } = useTargets(sourceProject ?? projectId, chosen);
  const { busy, close, insert } = useQuoteInsertion(target, quote, onClose);
  // Made once the sources are read, which the quote waits for. A list that changes later must not
  // move the paste to another task.
  if (quote && chosen === undefined && open[0]) setChosen(open[0].id);
  const paste = async () => {
    if (!quote || !chosen || !agents?.list.data || agents.list.error || agents.list.isFetching) return;
    const inserted = await insert((task) => addQuote(task.id, quote.text));
    if (!inserted) return;
    if (inserted.answer !== "added") return setRefused(inserted.answer);
    useToasts.getState().push({
      tone: "ok",
      title: `‘${inserted.task.title}’의 초안에 붙였습니다`,
      action: { label: "열기", run: () => openTarget({ kind: "agent", id: chosen }) },
    });
    close();
  };
  const code = error instanceof RpcError ? error.code : undefined;
  const locked = code === "secrets_locked";
  return (
    <Dialog
      open
      onOpenChange={(next) => !next && close()}
      title="대화에 인용"
      width={720}
      footer={
        <>
          <Button onClick={close}>닫기</Button>
          {quote && (
            <CollectButton
              disabled={busy}
              after={close}
              read={(client) => {
                const origin = picked.lines[0]?.src;
                const target =
                  origin?.kind === "run" &&
                  picked.lines.every((line) => line.src.kind === "run" && line.src.runId === origin.runId)
                    ? origin.runId
                    : "선택한 로그";
                return capture(client, {
                  kind: "log",
                  target,
                  projectId: sourceProject ?? projectId,
                  start: 1,
                  end: Math.max(1, quote.lines),
                  excerpt: quote.text,
                  masked: quote.masked,
                  revision: "unknown",
                });
              }}
            />
          )}
          {quote && (
            <Button
              variant="primary"
              disabled={busy || !target || !agents?.list.data || !!agents.list.error || agents.list.isFetching}
              onClick={() => void paste()}
            >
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
          {!agents?.list.data || agents.list.error ? (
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
                disabled={busy}
                value={target?.id ?? ""}
                onChange={(event) => {
                  setChosen(event.target.value);
                  setRefused(undefined);
                }}
              >
                {!target && (
                  <option disabled value="">
                    에이전트 작업을 다시 선택하세요
                  </option>
                )}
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
