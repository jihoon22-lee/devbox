import type { RpcClient } from "../../rpc/client";
import type { InsertSource, LogLine, LogSource } from "../../rpc/gen/rpc";
import { shownNoteText, shownTime } from "./LogBody";
import type { LogRow } from "./logState";
import { sourceKey } from "./model";

/** What is picked in a log list, as the user sees it. Each source is named once, in the order of the lines. */
export interface PickedLog {
  text: string;
  sources: LogSource[];
}

/** The part of `node` inside `range`. */
function partOf(node: Node, range: Range): string {
  if (!range.intersectsNode(node)) return "";
  const part = document.createRange();
  part.selectNodeContents(node);
  if (range.compareBoundaryPoints(Range.START_TO_START, part) > 0)
    part.setStart(range.startContainer, range.startOffset);
  if (range.compareBoundaryPoints(Range.END_TO_END, part) < 0) part.setEnd(range.endContainer, range.endOffset);
  return part.toString();
}

/** The browser joins the columns of a row with line breaks; a line of a log stays one line. */
const inOneLine = (columns: (string | null)[]) => columns.filter(Boolean).join(" ");

/** All selected rows, even after the list recycles their elements. Notes have no 200-line quote cap. */
export function pickedLines(lines: readonly LogLine[]): PickedLog {
  const sources = new Map<string, LogSource>();
  const text = lines.map((line) => {
    sources.set(sourceKey(line.src), line.src);
    const body = shownNoteText(line);
    if (lines.length === 1) return body;
    const time = shownTime(line.ts);
    return inOneLine([time.date + time.clock + time.zone, line.stream, body]);
  });
  return { text: text.join("\n"), sources: [...sources.values()] };
}

/**
 * The selected text of one line, or every line the selection touches, whole, each with its time and
 * stream. A line of which no letter is selected does not count. `null` when the selection is not one of
 * this list.
 */
export function pickedLog(list: HTMLElement, lines: readonly LogRow[]): PickedLog | null {
  const selection = window.getSelection();
  if (!selection?.rangeCount) return null;
  const range = selection.getRangeAt(0);
  if (!list.contains(range.startContainer)) return null;
  const rows = [...list.querySelectorAll<HTMLElement>("[data-source]")]
    .map((row) => ({ row, parts: [...row.children].map((column) => partOf(column, range)) }))
    .filter(({ parts }) => parts.some(Boolean));
  const last = rows.at(-1)?.row;
  if (!last) return null;
  if (!list.contains(range.endContainer)) {
    // Three clicks on the last line end the selection at the start of whatever follows the list.
    const behind = document.createRange();
    behind.setStartAfter(last);
    behind.setEnd(range.endContainer, range.endOffset);
    if (behind.toString().trim()) return null;
  }
  const keys = new Set(rows.map(({ row }) => row.dataset.source));
  const sources = new Map<string, LogSource>();
  for (const line of lines) if (!("gap" in line)) sources.set(sourceKey(line.src), line.src);
  return {
    text:
      rows.length === 1
        ? inOneLine(rows[0]!.parts)
        : rows.map(({ row }) => inOneLine([...row.children].map((column) => column.textContent))).join("\n"),
    sources: [...keys].flatMap((key) => sources.get(key ?? "") ?? []),
  };
}

const NAME_WAIT_MS = 2000;
/** The most sources a note takes with one text. */
const MAX_SOURCES = 8;

/** `undefined` for a failed read, and for one that takes too long. */
const soon = <T>(read: Promise<T>): Promise<T | undefined> =>
  new Promise((resolve) => {
    const timer = setTimeout(resolve, NAME_WAIT_MS);
    const settle = (value?: T) => {
      clearTimeout(timer);
      resolve(value);
    };
    read.then(settle, () => settle());
  });

/** The names of the sources, for the line above the text. A source that cannot be read goes by its ID. Never throws. */
export async function sourceNames(client: RpcClient, sources: readonly LogSource[]): Promise<InsertSource[]> {
  const named = sources.length > MAX_SOURCES ? sources.slice(0, MAX_SOURCES - 1) : sources;
  const containers = named.some(({ kind }) => kind === "container")
    ? soon(client.call("runtime.containers", {}))
    : undefined;
  const nameOf = async (source: LogSource): Promise<InsertSource> => {
    if (source.kind === "file") return { kind: "log", label: source.path };
    if (source.kind === "container") {
      const found = (await containers)?.items.find(({ id }) => id === source.id);
      return { kind: "log", label: `컨테이너 ${found?.name ?? source.id.slice(0, 8)}` };
    }
    const found = await soon(client.call("runtime.get", { runId: source.runId }));
    const label = found ? `${found.run.defId} 실행` : `실행 ${source.runId.slice(0, 8)}`;
    return { kind: "run", id: source.runId, label };
  };
  const names = await Promise.all(named.map(nameOf));
  // The daemon takes no control characters, and the path of a file may hold some.
  for (const name of names) name.label = name.label.replace(/\p{Cc}/gu, "\uFFFD");
  const more = sources.length - named.length;
  return more ? [...names, { kind: "log", label: `외 ${more}곳` }] : names;
}
