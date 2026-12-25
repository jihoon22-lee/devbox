import { useEffect, useMemo, useRef, useState } from "react";
import type { ClientStream } from "../../rpc/client-streams";
import type { LogFilter, LogLine, LogSource, OpenLogs } from "../../rpc/gen/rpc";
import { useRpcSession } from "../../rpc/RpcProvider";
import { usePageVisible } from "../../shell/visibility";
import { type KeptLog, type LogRow, logKey, sameLine } from "./logState";
import { LiveLogBuffer, retainLogLines } from "./model";

interface LogSnapshot {
  lines: LogRow[];
  /** Only while the rows kept from before are what is shown. */
  held?: true;
  error: string | null;
  ended: boolean;
}
const empty: LogSnapshot = { lines: [], error: null, ended: false };
/** How long a new read may take to reach the line the kept rows end with. */
const CATCH_UP_MS = 5000;

/** Docker replays at most 200 records. Its two pipes can reach live output independently.
 * Consume exact matches once, stopping at the first new record on each pipe.
 */
function replay(rows: readonly LogRow[]) {
  const pipes = new Map<string, Map<LogLine, number>>();
  const counts = new Map<string, number>();
  const pipeOf = (line: LogLine) => (line.src.kind === "container" ? [line.src.id, line.stream].join(":") : "");
  function forget(line: LogRow) {
    if ("gap" in line) return;
    const pipe = pipeOf(line);
    const records = pipes.get(pipe);
    const left = records?.get(line);
    if (!records || !left) return;
    if (left === 1) records.delete(line);
    else records.set(line, left - 1);
    if (!records.size) pipes.delete(pipe);
  }
  for (const line of rows) {
    if ("gap" in line || line.src.kind !== "container") continue;
    const pipe = pipeOf(line);
    const records = pipes.get(pipe) ?? new Map<LogLine, number>();
    pipes.set(pipe, records);
    records.set(line, (records.get(line) ?? 0) + 1);
  }
  let overlap = false;
  return {
    forget,
    overlaps: () => overlap,
    accept: (line: LogLine) => {
      if (line.src.kind !== "container" || !pipes.size) return true;
      const pipe = pipeOf(line);
      const total = (counts.get(line.src.id) ?? 0) + 1;
      counts.set(line.src.id, total);
      const records = pipes.get(pipe);
      if (!records) return true;
      if (total <= 200) {
        for (const prior of records.keys()) {
          if (prior.ts !== line.ts || prior.text !== line.text) continue;
          forget(prior);
          overlap = true;
          return false;
        }
      }
      pipes.delete(pipe);
      return true;
    },
  };
}

function standIn(log: KeptLog | undefined, key: string, retry: number) {
  if (log?.key !== key || !log.rows.length) return;
  const tail = (JSON.parse(key) as OpenLogs).from === "tail";
  const last = log.rows.at(-1)!;
  const gap = tail && !("gap" in last) ? ({ gap: true } as const) : undefined;
  const rows = gap ? retainLogLines<LogRow>(log.rows, [gap]) : log.rows;
  return { key, retry, tail, rows, gap, last: log.last };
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
    first && first.key === one.key && first.retry === one.retry && (!reading.current || reading.current === one)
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
    const last = before?.last;
    let gap = before?.gap;
    let held = !!before?.tail;
    let disposed = false;
    let ended = false;
    let shown = false;
    let catchingUp = !!before && !before.tail;
    let timer: number | undefined;
    let deadline: number | undefined;
    let stream: ClientStream | undefined;
    const live = new LiveLogBuffer<{ gap: true }>(
      (line) => {
        if (initial && !initial.accept(line)) return false;
        held = false;
        return true;
      },
      before?.tail ? before.rows : [],
      initial?.forget,
    );
    const publish = (error: string | null = null) => {
      if (!shown) {
        // The ring now owns the restored rows. Release both prior snapshots.
        setFirst(undefined);
        if (initial && kept?.current?.key === request.key) kept.current = undefined;
      }
      shown = true;
      catchingUp = false;
      window.clearTimeout(deadline);
      if (gap && initial?.overlaps() && params.sources.length === 1 && params.sources[0]!.kind === "container") {
        live.removeGap(gap);
        gap = undefined;
      }
      const lines = live.snapshot();
      setSnapshot({ request, view: { lines, error, ended, ...(held ? { held: true } : {}) } });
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
              if (!last || live.snapshot().findLast((line) => sameLine(line, last))) publish();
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
