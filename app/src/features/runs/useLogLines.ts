import { useEffect, useMemo, useRef, useState } from "react";
import type { ClientStream } from "../../rpc/client-streams";
import type { LogFilter, LogLine, LogSource, OpenLogs } from "../../rpc/gen/rpc";
import { useRpcSession } from "../../rpc/RpcProvider";
import { type KeptLog, type LogRow, logKey, sameLine } from "./logState";
import { LiveLogBuffer } from "./model";

interface LogSnapshot {
  lines: LogRow[];
  /** Only while the rows kept from before are what is shown. */
  held?: true;
  error: string | null;
  ended: boolean;
}
const empty: LogSnapshot = { lines: [], error: null, ended: false };
/** As many rows as the live buffer holds, also with kept rows in front. */
const MAX_ROWS = 10_000;
/** How long a new read may take to reach the line the kept rows end with. */
const CATCH_UP_MS = 5000;

/**
 * A container's live read starts with its last lines, of which the kept rows may have some: those up to the
 * newest kept one. Docker's times all have one width, so they compare as text.
 */
function unseen(kept: readonly LogRow[]): (line: LogLine) => boolean {
  const newest = new Map<string, string>();
  for (const row of kept)
    if (!("gap" in row) && row.src.kind === "container" && row.ts > (newest.get(row.src.id) ?? ""))
      newest.set(row.src.id, row.ts);
  return (line) => {
    if (line.src.kind !== "container") return true;
    const last = newest.get(line.src.id) ?? "";
    return line.ts > last || (line.ts === last && !kept.some((row) => sameLine(row, line)));
  };
}

export function useLogLines(
  sources: LogSource[],
  filter: LogFilter,
  retry: number,
  kept?: { current: KeptLog | undefined },
) {
  const { client, state, generation } = useRpcSession();
  // React can batch a reconnect into one ready-to-ready render. A new
  // Welcome replaces the transport even when the daemon generation is unchanged.
  const { welcomeCount } = client;
  const key = logKey(sources, filter);
  // Hide the old rows on the very render that changes the subscription, before effect cleanup.
  const request = useMemo(
    () => ({ client, state, generation, welcomeCount, key, retry }),
    [client, state, generation, welcomeCount, key, retry],
  );
  // Kept rows stand in for the first read of this screen alone. A live tail goes on below them, after a
  // gap; a read from the start replaces them.
  const [first] = useState(() => {
    const log = kept?.current;
    if (log?.key !== key || !log.rows.length) return;
    const tail = (JSON.parse(key) as OpenLogs).from === "tail";
    const last = log.rows.at(-1)!;
    return { log, retry, tail, rows: tail && !("gap" in last) ? [...log.rows, { gap: true } as const] : log.rows };
  });
  /** The request that was the first to open a stream. */
  const reading = useRef<typeof request>(undefined);
  const standsIn = (one: typeof request) =>
    first && first.log.key === one.key && first.retry === one.retry && (!reading.current || reading.current === one)
      ? first
      : undefined;
  const [snapshot, setSnapshot] = useState<{ request: typeof request; view: LogSnapshot }>();
  // biome-ignore lint/correctness/useExhaustiveDependencies: `first` never changes, and only a new request opens.
  useEffect(() => {
    const params: OpenLogs = JSON.parse(request.key);
    setSnapshot(undefined);
    if (request.state !== "ready" || params.sources.length === 0) return;
    reading.current ??= request;
    const before = standsIn(request);
    const added = before?.tail ? unseen(before.rows) : undefined;
    let disposed = false;
    let ended = false;
    let shown = false;
    let catchingUp = !!before && !before.tail;
    let timer: number | undefined;
    let deadline: number | undefined;
    let stream: ClientStream | undefined;
    const live = new LiveLogBuffer();
    const publish = (error: string | null = null) => {
      shown = true;
      catchingUp = false;
      window.clearTimeout(deadline);
      const all = live.snapshot();
      const lines = added ? all.filter(added) : all;
      // The read of one container that reached a kept line lost nothing in between: no gap then.
      const whole = lines.length < all.length && params.sources.length === 1 && params.sources[0]!.kind === "container";
      const old = whole ? before?.log.rows : before?.rows;
      const view: LogSnapshot = !before?.tail
        ? { lines, error, ended }
        : lines.length
          ? { lines: [...old!, ...lines].slice(-MAX_ROWS), error, ended }
          : { lines: old!, held: true, error, ended };
      setSnapshot({ request, view });
    };
    const finish = (error: string | null = null) => {
      ended = true;
      window.clearTimeout(timer);
      publish(error);
    };
    const close = () => {
      stream?.end();
      stream = undefined;
    };
    if (catchingUp) deadline = window.setTimeout(publish, CATCH_UP_MS);
    void request.client
      .openStream("logs.open", params, {
        onData(bytes, ack) {
          try {
            if (disposed || ended || !live.push(bytes)) return;
            if (catchingUp) {
              // Wait for the line the kept rows end with: swapping at the first one seen again would
              // let the later lines push the place the user looks at out of the buffer.
              const last = before!.log.last;
              if (!last || live.snapshot().findLast((line: LogLine) => sameLine(line, last))) publish();
              return;
            }
            // No animation frame is required in a background window. New rows
            // never postpone an already scheduled update or hold stream credit.
            if (!shown) publish();
            else if (timer === undefined) {
              timer = window.setTimeout(() => {
                timer = undefined;
                if (!disposed && !ended) publish();
              }, 16);
            }
          } catch {
            finish("로그를 읽지 못했습니다. 다시 연결해 주세요.");
          } finally {
            ack();
          }
          if (ended) close();
        },
        onEnd() {
          if (disposed || ended) return;
          try {
            live.finish();
            finish();
          } catch {
            finish("로그 줄을 끝까지 받지 못했습니다.");
          }
        },
      })
      .then((opened) => {
        if (disposed || ended) opened.end();
        else stream = opened;
      })
      .catch(() => {
        if (!disposed) finish("로그를 열지 못했습니다. 소스와 필터를 확인해 주세요.");
      });
    return () => {
      disposed = true;
      window.clearTimeout(timer);
      window.clearTimeout(deadline);
      close();
    };
  }, [request]);
  const waiting = standsIn(request);
  const view: LogSnapshot =
    snapshot?.request === request
      ? snapshot.view
      : waiting
        ? { lines: waiting.rows, held: true, error: null, ended: false }
        : empty;
  return { ...view, connected: state === "ready" };
}
