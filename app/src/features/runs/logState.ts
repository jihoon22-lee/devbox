import { useCallback, useLayoutEffect, useRef, useState } from "react";
import type { LogFilter, LogLine, LogSource, LogStream, OpenLogs } from "../../rpc/gen/rpc";
import { useKept } from "../../workbench/kept";
import { sourceKey } from "./model";

/** What a log in a hidden tab remembers: how it was read and looked at. The stream itself closes. */
export interface LogState {
  toolsOpen: boolean;
  sources: LogSource[];
  query: string;
  regex: boolean;
  stream: LogStream | "";
  filter: LogFilter;
  follow: boolean;
}

/** Under another first set of sources (a retarget) the state starts anew. */
export function useLogState(initial: LogSource[]): [LogState, (patch: Partial<LogState>) => void] {
  const [state, set] = useKept<LogState>(`log:${JSON.stringify(initial)}`, () => ({
    toolsOpen: false,
    sources: initial,
    query: "",
    regex: false,
    stream: "",
    filter: {},
    follow: true,
  }));
  const patch = useCallback(
    (change: Partial<LogState>) =>
      set((now) =>
        Object.entries(change).every(([key, value]) => Object.is(now[key as keyof LogState], value))
          ? now
          : { ...now, ...change },
      ),
    [set],
  );
  return [state, patch];
}

/** One row of the log list. A gap is where lines are missing from the time the tab was hidden. */
export type LogRow = LogLine | { gap: true };
/**
 * The rows shown when the log was left. `key` is the sources and the applied filter, `top` the row of
 * `rows` at the top (used only when not following), `last` the last run line received by then.
 */
export interface KeptLog {
  key: string;
  rows: LogRow[];
  top: number;
  last?: LogLine;
}
const KEPT_ROWS = 500;
const KEPT_BEFORE_TOP = 100;

/** What `logs.open` is asked for, and what kept rows belong to. */
export function logKey(sources: LogSource[], filter: LogFilter): string {
  // A short run may finish before this view opens. Read its retained history,
  // then follow the same stream; file/container-only selections remain live tails.
  const from = sources.some((source) => source.kind === "run") ? { offset: 0 } : "tail";
  return JSON.stringify({ sources, from, filter } satisfies OpenLogs);
}

export const sameLine = (row: LogRow, line: LogLine): boolean =>
  !("gap" in row) &&
  row.text === line.text &&
  row.ts === line.ts &&
  row.stream === line.stream &&
  sourceKey(row.src) === sourceKey(line.src);

const lastRunLine = (rows: LogRow[]) =>
  rows.findLast((row): row is LogLine => !("gap" in row) && row.src.kind === "run");

/**
 * Keeps the rows around the place the user looks at when the log leaves the screen, and finds that place
 * again when a new read takes over from the kept rows.
 */
export function useKeptLog(
  kept: { current: KeptLog | undefined },
  view: {
    key: string;
    rows: LogRow[];
    held: boolean;
    follow: boolean;
    /** A window of past lines is over the live rows. */
    searching: boolean;
    /** Whether the new read starts over, so that the rows move. */
    replaces: boolean;
  },
  resume: () => void,
) {
  const [startAt, setStartAt] = useState(() =>
    !view.follow && kept.current?.key === view.key ? { index: kept.current.top } : undefined,
  );
  const top = useRef(startAt?.index ?? 0);
  const latest = useRef(view);
  const leave = useRef(resume);

  useLayoutEffect(() => {
    const before = latest.current;
    latest.current = view;
    leave.current = resume;
    if (view.follow || view.searching || !view.rows.length || before.key !== view.key) return;
    if (!view.replaces) {
      // Tail reads keep row identity. When the head leaves, keep the same
      // visible row, or the oldest remaining one if that row also left.
      if (!top.current || before.rows[top.current] === view.rows[top.current]) return;
      const index = Math.max(0, view.rows.indexOf(before.rows[top.current]!));
      if (index !== top.current) {
        top.current = index;
        setStartAt({ index });
      }
      return;
    }
    if (!before.held || view.held) return;
    // From the row that was at the top downwards, the first one the new read has.
    let index = 0;
    for (let at = top.current; at < before.rows.length; at++) {
      const row = before.rows[at]!;
      if ("gap" in row) continue;
      const found = view.rows.findLastIndex((other) => sameLine(other, row));
      if (found < 0) continue;
      index = found;
      break;
    }
    top.current = index;
    setStartAt({ index });
  });

  useLayoutEffect(
    () => () => {
      const { key, rows, held, follow, searching } = latest.current;
      // Past lines are not kept: the log comes back at its end.
      if (searching) leave.current();
      // An empty log does not replace what was kept before it.
      if (!rows.length) return;
      // Still the kept rows: only the place in them may have changed.
      if (held && kept.current?.key === key) {
        kept.current = { ...kept.current, top: top.current };
        return;
      }
      const followed = follow || searching;
      const start = followed ? Math.max(0, rows.length - KEPT_ROWS) : Math.max(0, top.current - KEPT_BEFORE_TOP);
      kept.current = {
        key,
        rows: rows.slice(start, start + KEPT_ROWS),
        top: followed ? 0 : top.current - start,
        last: lastRunLine(rows),
      };
    },
    [kept],
  );

  const onTopChange = useCallback((index: number) => {
    if (!latest.current.searching) top.current = index;
  }, []);
  return { startAt, onTopChange };
}
