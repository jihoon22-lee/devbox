import {
  type HTMLAttributes,
  type PointerEvent as ReactPointerEvent,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { RpcClient } from "../../rpc/client";
import type { LogLine, LogSource, QuoteTitle } from "../../rpc/gen/rpc";
import { shownText } from "./LogBody";
import type { LogRow } from "./logState";
import { sourceKey } from "./model";
import { ownerOf, projectOf } from "./owner";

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

const isLine = (row: LogRow): row is LogLine => !("gap" in row);
const linesOf = (rows: readonly LogRow[]) => rows.filter(isLine);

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

/** How a row's element says which line it shows. */
const ids = new WeakMap<LogLine, number>();
let lastId = 0;
const lineId = (line: LogLine) => {
  let id = ids.get(line);
  if (id === undefined) ids.set(line, (id = ++lastId));
  return id;
};

/** The line at the height `y`, held to the first and last row the list shows. */
function lineAt(list: Element, y: number): number | undefined {
  const view = list.getBoundingClientRect();
  let found: HTMLElement | undefined;
  for (const element of list.querySelectorAll<HTMLElement>("[data-line]")) {
    const { top, bottom } = element.getBoundingClientRect();
    if (bottom <= view.top || top >= view.bottom) continue;
    if (found && top > y) break;
    found = element;
  }
  return found && Number(found.dataset.line);
}

/** The lines picked in a log list, remembered as line objects: rows that left the screen stay picked. */
export function useLogSelection(rows: readonly LogRow[]) {
  const [pick, setPick] = useState<Pick | null>(null);
  /** Ends the drag in progress. */
  const release = useRef<() => void>(undefined);
  // The drag's listeners outlive the render that started it.
  const latest = useRef(rows);
  latest.current = rows;
  const range = useMemo(() => pickedRange(rows, pick), [rows, pick]);
  const marked = useMemo(() => new Set<LogRow>(range), [range]);
  useEffect(() => () => release.current?.(), []);
  // A trimmed buffer keeps one of its end lines. Rows with neither were replaced, so the pick's lines are no more.
  const previous = useRef(rows);
  useLayoutEffect(() => {
    const before = previous.current;
    previous.current = rows;
    if (before === rows) return;
    const ends = [before.find(isLine), before.findLast(isLine)];
    if (
      ends.some((line) => line && rows.includes(line)) &&
      (!pick || range.length || (!pick.last && rows.includes(pick.anchor)))
    )
      return;
    release.current?.();
    setPick(null);
  }, [rows, pick, range]);
  const extend = (anchor: LogLine, end: LogLine) => {
    const up = latest.current.indexOf(end) < latest.current.indexOf(anchor);
    const first = up ? end : anchor;
    const last = up ? anchor : end;
    setPick((old) => (old?.first === first && old.last === last ? old : { anchor, first, last }));
  };
  /** Follows the pointer itself until the button is up: rows that move under it start nothing. */
  const drag = (anchor: LogLine, down: ReactPointerEvent) => {
    release.current?.();
    const list = down.currentTarget.closest('[role="log"]');
    let y = down.clientY;
    let dragging = false;
    let frame = 0;
    const update = () => {
      frame = 0;
      const id = list ? lineAt(list, y) : undefined;
      // Without a row under it, a line never drawn has no ID either and would match.
      if (id === undefined) return;
      const line = latest.current.find((row): row is LogLine => isLine(row) && ids.get(row) === id);
      if (line) extend(anchor, line);
    };
    const move = (event: PointerEvent) => {
      if (!(event.buttons & 1)) return stop();
      y = event.clientY;
      dragging ||= Math.hypot(event.clientX - down.clientX, y - down.clientY) > DRAG_PX;
      if (dragging) update();
    };
    // The rows of the new place are drawn by the next frame.
    const scroll = () => {
      if (dragging) frame ||= requestAnimationFrame(update);
    };
    const stop = () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", stop);
      window.removeEventListener("pointercancel", stop);
      list?.removeEventListener("scroll", scroll);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", stop);
    window.addEventListener("pointercancel", stop);
    list?.addEventListener("scroll", scroll);
    release.current = stop;
  };
  return {
    /** Resolve a browser range before the virtual list recycles any of its elements. */
    native: (element: HTMLElement) => {
      const selection = window.getSelection();
      if (
        !selection?.rangeCount ||
        selection.isCollapsed ||
        !element.contains(selection.anchorNode) ||
        !element.contains(selection.focusNode)
      )
        return [];
      const browser = selection.getRangeAt(0);
      const selected = new Set(
        [...element.querySelectorAll<HTMLElement>("[data-line]")]
          .filter((node) => browser.intersectsNode(node))
          .map((node) => Number(node.dataset.line)),
      );
      return linesOf(rows).filter((line) => selected.has(ids.get(line) ?? -1));
    },
    /** Every picked line, past the limits of a quote. */
    all: () => range,
    picked: (): PickedLog | null => (range.length ? capLines(range) : null),
    isPicked: (row: LogRow) => marked.has(row),
    clear: () => {
      release.current?.();
      setPick(null);
    },
    handlers: (row: LogLine): HTMLAttributes<HTMLDivElement> & { "data-line": number } => ({
      "data-line": lineId(row),
      onPointerDown: (event) => {
        // The other buttons open menus on what is picked.
        if (event.button !== 0) return;
        const anchor = event.shiftKey ? (pick?.anchor ?? row) : row;
        if (event.shiftKey) extend(anchor, row);
        else setPick({ anchor: row, first: row });
        drag(anchor, event);
      },
      onDoubleClick: () => extend(row, row),
    }),
  };
}

/** Rejects after the wait even when the daemon never answers the cancel. */
function within<T>(read: Promise<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("timeout")), TITLE_WAIT_MS);
    read.then(resolve, reject).finally(() => clearTimeout(timer));
  });
}

async function describe(client: RpcClient, source: LogSource): Promise<{ title: string; projectId?: string }> {
  if (source.kind === "file") return { title: source.path };
  try {
    if (source.kind === "run") {
      const { run } = await within(client.call("runtime.get", { runId: source.runId }));
      return { title: `${run.defId} 실행`, projectId: projectOf(ownerOf(run)) };
    }
    const { items } = await within(client.call("runtime.containers", {}));
    const found = items.find((item) => item.id === source.id);
    if (found) return { title: `컨테이너 ${found.name}`, projectId: found.projectId };
  } catch {
    // The ID still tells the sources apart.
  }
  const id = source.kind === "run" ? `실행 ${source.runId.slice(0, 8)}` : `컨테이너 ${source.id.slice(0, 8)}`;
  return { title: id };
}

/**
 * A readable name for each source of the lines, in the order they first appear, and the project
 * they all belong to, if there is one.
 */
export async function describeSources(
  client: RpcClient,
  lines: LogLine[],
): Promise<{ titles: QuoteTitle[]; projectId?: string }> {
  const sources = new Map(lines.map((line) => [sourceKey(line.src), line.src]));
  const found = await Promise.all(
    [...sources.values()].map(async (source) => ({ source, ...(await describe(client, source)) })),
  );
  const projectId = found[0]?.projectId;
  return {
    // The daemon takes no control characters, and a file's path may hold some.
    titles: found.map(({ source, title }) => {
      const same = found.filter((item) => item.title === title);
      if (source.kind === "run" && same.length > 1) {
        const short = source.runId.slice(0, 8);
        const collision = same.some(
          (item) => item.source !== source && item.source.kind === "run" && item.source.runId.startsWith(short),
        );
        title += ` · ${collision ? source.runId : short}`;
      }
      return { source, title: title.replace(/\p{Cc}/gu, "\uFFFD") };
    }),
    projectId: found.every((one) => one.projectId === projectId) ? projectId : undefined,
  };
}

/** A readable name for each source of the lines, in the order they first appear. */
export const sourceTitles = async (client: RpcClient, lines: LogLine[]): Promise<QuoteTitle[]> =>
  (await describeSources(client, lines)).titles;
