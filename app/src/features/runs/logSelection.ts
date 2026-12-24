import { type HTMLAttributes, useMemo, useRef, useState } from "react";
import type { RpcClient } from "../../rpc/client";
import type { LogLine, LogSource, QuoteTitle } from "../../rpc/gen/rpc";
import { shownText } from "./LogBody";
import type { LogRow } from "./logState";
import { sourceKey } from "./model";

/** In the order of the screen: the last 200 lines and 256 KiB of text. `skipped` were left out in front. */
export interface PickedLog {
  lines: LogLine[];
  skipped: number;
}
const MAX_LINES = 200;
const MAX_BYTES = 256 * 1024;
const TITLE_WAIT_MS = 2000;
/** A pointer that moves less than this on one row is a click, not a drag. */
const DRAG_PX = 3;

const linesOf = (rows: readonly LogRow[]) => rows.filter((row): row is LogLine => !("gap" in row));

export function capLines(lines: LogLine[]): PickedLog {
  const encoder = new TextEncoder();
  let first = lines.length;
  let bytes = 0;
  while (first > 0 && lines.length - first < MAX_LINES) {
    bytes += encoder.encode(shownText(lines[first - 1]!)).length;
    if (bytes > MAX_BYTES) break;
    first--;
  }
  return { lines: lines.slice(first), skipped: first };
}

/** `first` is above `last` on the screen. Without `last` only the start of a later range is set. */
type Pick = { anchor: LogLine; first: LogLine; last?: LogLine };

function pickedRange(rows: readonly LogRow[], pick: Pick | null): LogLine[] {
  if (!pick?.last) return [];
  const first = rows.indexOf(pick.first);
  const last = rows.indexOf(pick.last);
  if (first < 0 && last < 0) return [];
  // The buffer drops lines in front; a search window drops them at the end.
  return linesOf(rows.slice(Math.max(0, first), last < 0 ? rows.length : last + 1));
}

/** The lines picked in a log list, remembered as line objects: rows that left the screen stay picked. */
export function useLogSelection(rows: readonly LogRow[]) {
  const [pick, setPick] = useState<Pick | null>(null);
  const press = useRef<{ anchor: LogLine; x: number; y: number } | null>(null);
  const range = useMemo(() => pickedRange(rows, pick), [rows, pick]);
  const marked = useMemo(() => new Set<LogRow>(range), [range]);
  const extend = (anchor: LogLine, end: LogLine) => {
    const up = rows.indexOf(end) < rows.indexOf(anchor);
    setPick({ anchor, first: up ? end : anchor, last: up ? anchor : end });
  };
  return {
    /** Every picked line, past the limits of a quote. */
    all: () => range,
    picked: (): PickedLog | null => (range.length ? capLines(range) : null),
    isPicked: (row: LogRow) => marked.has(row),
    clear: () => {
      press.current = null;
      setPick(null);
    },
    handlers: (row: LogLine): HTMLAttributes<HTMLDivElement> => {
      const drag: NonNullable<HTMLAttributes<HTMLDivElement>["onPointerMove"]> = (event) => {
        const from = press.current;
        if (!from || !(event.buttons & 1)) return;
        const moved = Math.hypot(event.clientX - from.x, event.clientY - from.y) > DRAG_PX;
        if (row !== from.anchor || moved) extend(from.anchor, row);
      };
      return {
        onPointerDown: (event) => {
          // The other buttons open menus on what is picked.
          if (event.button !== 0) return;
          const anchor = event.shiftKey ? (pick?.anchor ?? row) : row;
          press.current = { anchor, x: event.clientX, y: event.clientY };
          // A release anywhere ends the drag: a later press elsewhere must not extend the pick.
          const release = () => {
            press.current = null;
            window.removeEventListener("pointerup", release);
            window.removeEventListener("pointercancel", release);
          };
          window.addEventListener("pointerup", release);
          window.addEventListener("pointercancel", release);
          if (event.shiftKey) extend(anchor, row);
          else setPick({ anchor: row, first: row });
        },
        onPointerMove: drag,
        onPointerEnter: drag,
        onDoubleClick: () => extend(row, row),
      };
    },
  };
}

/** Rejects after the wait even when the daemon never answers the cancel. */
function within<T>(read: Promise<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("timeout")), TITLE_WAIT_MS);
    read.then(resolve, reject).finally(() => clearTimeout(timer));
  });
}

async function sourceTitle(client: RpcClient, source: LogSource): Promise<string> {
  if (source.kind === "file") return source.path;
  try {
    if (source.kind === "run") {
      const { run } = await within(client.call("runtime.get", { runId: source.runId }));
      return `${run.defId} 실행`;
    }
    const { items } = await within(client.call("runtime.containers", {}));
    const found = items.find((item) => item.id === source.id);
    if (found) return `컨테이너 ${found.name}`;
  } catch {
    // The ID still tells the sources apart.
  }
  return source.kind === "run" ? `실행 ${source.runId.slice(0, 8)}` : `컨테이너 ${source.id.slice(0, 8)}`;
}

/** A readable name for each source of the lines, in the order they first appear. */
export function sourceTitles(client: RpcClient, lines: LogLine[]): Promise<QuoteTitle[]> {
  const sources = new Map(lines.map((line) => [sourceKey(line.src), line.src]));
  return Promise.all(
    [...sources.values()].map(async (source) => ({
      source,
      // The daemon takes no control characters, and a file's path may hold some.
      title: (await sourceTitle(client, source)).replace(/\p{Cc}/gu, "\uFFFD"),
    })),
  );
}
