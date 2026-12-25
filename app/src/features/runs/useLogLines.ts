import { useEffect, useMemo, useRef, useState } from "react";
import type { ClientStream } from "../../rpc/client-streams";
import type { LogFilter, LogLine, LogSource, OpenLogs } from "../../rpc/gen/rpc";
import { useRpcSession } from "../../rpc/RpcProvider";
import { usePageVisible } from "../../shell/visibility";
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

/** Docker replays at most 200 records. Its two pipes can reach live output independently.
 * Consume exact matches once, stopping at the first new record on each pipe.
 */
function replay(rows: readonly LogRow[]) {
  const pipes = new Map<string, Map<string, number>>();
  const counts = new Map<string, number>();
  const key = (line: LogLine) => JSON.stringify([line.ts, line.text]);
  for (const line of rows) {
    if ("gap" in line || line.src.kind !== "container") continue;
    const pipe = `${line.src.id}:${line.stream}`;
    const records = pipes.get(pipe) ?? new Map<string, number>();
    pipes.set(pipe, records);
    const id = key(line);
    records.set(id, (records.get(id) ?? 0) + 1);
  }
  let overlap = false;
  return {
    overlaps: () => overlap,
    accept: (line: LogLine) => {
      if (line.src.kind !== "container" || !pipes.size) return true;
      const pipe = `${line.src.id}:${line.stream}`;
      const total = (counts.get(line.src.id) ?? 0) + 1;
      counts.set(line.src.id, total);
      const records = pipes.get(pipe);
      if (!records) return true;
      const id = key(line);
      const left = records.get(id) ?? 0;
      if (!left || total > 200) {
        pipes.delete(pipe);
        return true;
      }
      if (left === 1) records.delete(id);
      else records.set(id, left - 1);
      if (!records.size) pipes.delete(pipe);
      overlap = true;
      return false;
    },
  };
}

function standIn(log: KeptLog | undefined, key: string, retry: number) {
  if (log?.key !== key || !log.rows.length) return;
  const tail = (JSON.parse(key) as OpenLogs).from === "tail";
  const last = log.rows.at(-1)!;
  return { log, retry, tail, rows: tail && !("gap" in last) ? [...log.rows, { gap: true } as const] : log.rows };
}

export function useLogLines(
  sources: LogSource[],
  filter: LogFilter,
  retry: number,
  kept?: { current: KeptLog | undefined },
  paused = false,
) {
  const active = usePageVisible() && !paused;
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
  const [first, setFirst] = useState(() => standIn(kept?.current, key, retry));
  /** The request that was the first to open a stream. */
  const reading = useRef<typeof request>(undefined);
  const standsIn = (one: typeof request) =>
    first && first.log.key === one.key && first.retry === one.retry && (!reading.current || reading.current === one)
      ? first
      : undefined;
  const [snapshot, setSnapshot] = useState<{ request: typeof request; view: LogSnapshot }>();
  // biome-ignore lint/correctness/useExhaustiveDependencies: sample the last displayed snapshot only when the stream pauses.
  useEffect(() => {
    setSnapshot(undefined);
    if (!active) {
      reading.current = undefined;
      const rows = snapshot?.request === request ? snapshot.view.lines : undefined;
      if (rows?.length) {
        const last = rows.findLast((row): row is LogLine => !("gap" in row) && row.src.kind === "run");
        setFirst(standIn({ rows, last, key: request.key, top: 0 }, request.key, request.retry));
      }
      return;
    }
    const params: OpenLogs = JSON.parse(request.key);
    if (request.state !== "ready" || params.sources.length === 0) return;
    reading.current ??= request;
    const before = standsIn(request);
    const initial = before?.tail ? replay(before.rows) : undefined;
    let disposed = false;
    let ended = false;
    let shown = false;
    let catchingUp = !!before && !before.tail;
    let timer: number | undefined;
    let deadline: number | undefined;
    let stream: ClientStream | undefined;
    const live = new LiveLogBuffer(initial?.accept);
    const publish = (error: string | null = null) => {
      shown = true;
      catchingUp = false;
      window.clearTimeout(deadline);
      const lines = live.snapshot();
      // The read of one container that reached a kept line lost nothing in between: no gap then.
      const whole = initial?.overlaps() && params.sources.length === 1 && params.sources[0]!.kind === "container";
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
            // New rows never postpone an already scheduled update or hold stream credit.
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
  }, [request, active]);
  const waiting = standsIn(request);
  const view: LogSnapshot =
    snapshot?.request === request
      ? snapshot.view
      : waiting
        ? { lines: waiting.rows, held: true, error: null, ended: false }
        : empty;
  return { ...view, connected: state === "ready" };
}
