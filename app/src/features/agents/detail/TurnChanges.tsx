import { useEffect, useId, useRef, useState } from "react";
import type { TurnChanges as Page, TurnStep } from "../../../rpc/gen/rpc";
import { localizedError } from "../../../rpc/messages";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button } from "../../../ui";
import type { DiffRange } from "../../../ui/diff";
import { changeText } from "../chat/chatText";
import { OpenedContext, openedOf } from "../chat/opened";
import { ChatDiff } from "../chat/rows/ChatDiff";
import { changed } from "../chat/rows/summary";
import { useTaskFiles } from "../chat/taskFiles";
import { numbered } from "../chat/unseen";
import { useFeed } from "../chat/useFeed";
import type { AgentTask } from "../model";
import { QuoteButton } from "../quotes/QuoteDialog";
import s from "./Detail.module.css";
import { turnQuote } from "./quote";
import { commandsText, diffText, missingText, moreText } from "./turnText";

interface Origin {
  task?: AgentTask;
  turn?: string;
  onQuote?(): void;
}
function Step({ path, step, task, turn, onQuote }: { path: string; step: TurnStep } & Origin) {
  const [selection, pick] = useState<{ diff: string; range: DiffRange | { text: string } }>();
  const range = selection?.diff === step.diff ? selection.range : undefined;
  const canQuote = task !== undefined && task.state !== "closed" && turn !== undefined;

  const files = useTaskFiles();
  const { change, position, atMs, leftOut } = step;
  const current = files.inside(change.type === "move" ? change.to : path);
  const reasonId = useId();
  const reason =
    change.type === "delete"
      ? "삭제한 파일입니다."
      : current === undefined
        ? "작업 폴더 안의 파일인지 확인할 수 없습니다."
        : undefined;
  const file = { ...step, path };
  const counts = step.diff && changed([file]);
  const omission = leftOut > 0 ? <p>{missingText(leftOut)}</p> : undefined;
  return (
    <section data-step={position}>
      <div className={s.reviewActions}>
        <strong>{numbered(changeText(change))}</strong>
        <time>{new Date(atMs).toLocaleString("ko")}</time>
        {counts && (
          <span>
            +{counts.added} −{counts.removed}
          </span>
        )}
        {canQuote && range && (
          <QuoteButton
            task={task}
            onQuote={onQuote}
            {...turnQuote(
              {
                task: task.id,
                turn,
                path: change.type === "move" && "side" in range && range.side === "new" ? change.to : path,
              },
              range,
            )}
          />
        )}
        {!step.diff && (
          <>
            <Button
              size="sm"
              aria-disabled={!!reason}
              aria-describedby={reason ? reasonId : undefined}
              onClick={() => {
                if (!reason && current !== undefined) files.open(current);
              }}
            >
              파일 보기
            </Button>
            {reason && <span id={reasonId}>{reason}</span>}
          </>
        )}
      </div>
      {step.diff ? (
        <ChatDiff
          file={file}
          keep={`turn:${position}:${path}`}
          omission={omission}
          showText={diffText}
          onSelectLines={canQuote ? (range) => pick({ diff: step.diff, range }) : undefined}
        />
      ) : (
        <>
          {omission}
          <p>변경 내용을 저장하지 않았습니다</p>
        </>
      )}
    </section>
  );
}

function useTurn(id: string, turn?: string) {
  const { client, state } = useRpcSession();
  const feed = useFeed(id);
  const [page, setPage] = useState<Page>();
  const [error, setError] = useState<string>();
  const [waiting, setWaiting] = useState(true);
  const retry = useRef<() => void>(undefined);

  useEffect(() => {
    if (state !== "ready") return;
    let reading: AbortController | undefined;
    let running: string | null = null;
    const read = () => {
      reading?.abort();
      const request = new AbortController();
      reading = request;
      setWaiting(true);
      setError(undefined);
      client.call("agents.turn_changes", { id, turn }, { signal: request.signal }).then(
        (answer) => {
          if (request.signal.aborted) return;
          running = answer.running ? answer.turn : null;
          setPage(answer);
          setWaiting(false);
        },
        (failure) => {
          if (request.signal.aborted) return;
          setError(localizedError(failure, "회차의 변경을 읽지 못했습니다."));
          setWaiting(false);
        },
      );
    };
    // Timeline notices carry no item bodies. The feed resolves them and tells us when rows close.
    const closed = new Set<number>();
    let active = feed.conversation()?.turn;
    const rows = feed.onFiles((files) => {
      const before = closed.size;
      for (const file of files) {
        if (file.turn === (turn ?? active?.id ?? running)) closed.add(file.position);
      }
      if (closed.size !== before) read();
    });
    const status = feed.subscribe("conversation", () => {
      const prior = active;
      active = feed.conversation()?.turn;
      if (
        prior !== undefined &&
        prior?.id !== active?.id &&
        (turn === undefined || prior?.id === turn || active?.id === turn)
      )
        read();
    });
    retry.current = read;
    read();
    return () => {
      retry.current = undefined;
      reading?.abort();
      rows();
      status();
    };
  }, [client, state, id, turn, feed]);
  return { page, error, waiting, retry: () => retry.current?.() };
}

interface Props extends Origin {
  id: string;
  visit(turn: string): void;
  all(): void;
}

export function TurnChanges({ id, turn, visit, all, task, onQuote }: Props) {
  const { page, error, waiting, retry } = useTurn(id, turn);
  const stale = waiting || !!error;
  return (
    <div className={s.turnChanges} data-turn={page?.turn ?? undefined}>
      <p>도구가 알린 편집만 보입니다.</p>
      {waiting && <p role="status">변경 내용을 불러오는 중…</p>}
      {error && (
        <p role="alert">
          {error}{" "}
          <Button size="sm" onClick={retry}>
            다시 시도
          </Button>
        </p>
      )}
      {page && (
        <OpenedContext.Provider value={openedOf(id)}>
          {stale && <p>마지막으로 읽은 내용입니다.</p>}
          {page.commands > 0 && <p>{commandsText(page.commands)}</p>}
          {page.more > 0 && <p>{moreText(page.more)}</p>}
          {page.turn !== null && (
            <div className={s.reviewActions}>
              {page.previous !== null && (
                <Button aria-disabled={waiting} size="sm" onClick={() => !waiting && visit(page.previous!)}>
                  이전 회차
                </Button>
              )}
              {page.startedMs !== null && <time>{new Date(page.startedMs).toLocaleString("ko")}</time>}
              {page.running && <span>답변 중</span>}
              {page.next !== null && (
                <Button aria-disabled={waiting} size="sm" onClick={() => !waiting && visit(page.next!)}>
                  다음 회차
                </Button>
              )}
            </div>
          )}
          {!stale && !page.files.length && (
            <div>
              {!page.more && (
                <p>{page.turn === null ? "아직 답변이 없습니다." : "이 회차에 도구가 알린 편집이 없습니다."}</p>
              )}
              <Button size="sm" onClick={all}>
                전체 변경 보기
              </Button>
            </div>
          )}
          {page.files.map(({ path, steps }) => (
            <section key={path}>
              <h3>{numbered(path)}</h3>
              {steps.map((step, index) => (
                <Step
                  key={`${page.turn}:${step.position}:${index}`}
                  path={path}
                  step={step}
                  task={!stale && task?.id === id ? task : undefined}
                  turn={page.turn ?? undefined}
                  onQuote={onQuote}
                />
              ))}
            </section>
          ))}
        </OpenedContext.Provider>
      )}
    </div>
  );
}
