// The text of rows for the clipboard. A row that is not drawn has no text on the screen, so it is made from what is stored.
import type { ChatAsk, ChatFile, ChatItemBody, ChatOutput, TimelineItem } from "../../../rpc/gen/rpc";
import { changeText, INCOMPLETE, leftOutText, noticeText } from "./chatText";
import { COMPACTION, isBlank } from "./ItemView";
import { stateLine, TITLE } from "./RequestCard";
import { positionOf } from "./rowPlace";
import { commandLine, firstLine, indented, startsOpen, toolName } from "./rows/summary";

const lines = (...parts: (string | undefined)[]) => parts.filter(Boolean).join("\n");

const outputLines = ({ text, leftOut }: ChatOutput) => lines(leftOutText(leftOut), text);

const fileLines = (files: ChatFile[], whole: boolean) =>
  files.map(({ change, path, diff, leftOut }) =>
    lines(`${changeText(change)} ${path}`, ...(whole ? [leftOutText(leftOut), diff.replace(/\n$/, "")] : [])),
  );

/** What is asked, and what else its card says about it. */
function askLines(ask: ChatAsk): { asked: string; more: string } {
  if (ask.type === "question")
    return { asked: lines(ask.asker, ask.text), more: lines(...ask.fields.map((field) => field.label || field.name)) };
  return {
    asked: lines(TITLE[ask.action], ask.subject, ask.folder),
    more: lines(ask.reason, ...fileLines(ask.files, true)),
  };
}

/** The text of a row. `whole`: with what is folded. */
export function rowText(body: ChatItemBody, whole: boolean): string {
  switch (body.kind) {
    case "user":
    case "plan":
      return body.text;
    case "answer":
      return whole ? lines(body.text, ...body.questions.map((asked) => asked.label || asked.name)) : body.text;
    case "thinking":
      return whole ? body.text : "생각";
    case "command": {
      const command = commandLine(body.command);
      return whole ? lines(`$ ${command}`, outputLines(body.output)) : `$ ${firstLine(command)}`;
    }
    case "tool":
      return whole ? lines(toolName(body), indented(body.input), outputLines(body.output)) : toolName(body);
    case "files":
      return lines(...fileLines(body.files, whole), body.more > 0 ? `외 ${body.more}개` : undefined);
    case "request": {
      const { asked, more } = askLines(body.ask);
      return lines(asked, whole ? more : undefined, stateLine(body.state), body.complete ? undefined : INCOMPLETE);
    }
    case "compaction":
      return COMPACTION[body.status];
    case "preparation":
      return whole ? lines("준비 명령", outputLines(body.output)) : "준비 명령";
    case "notice":
      return noticeText(body);
    case "hidden":
      return `표시하지 않는 항목: ${body.name}`;
  }
}

const FOLDS: ReadonlySet<ChatItemBody["kind"]> = new Set(["command", "files", "tool", "thinking", "preparation"]);

/** The text of a row as it stands in the conversation: `opened` has what the reader folded and unfolded. */
export function shownText(item: TimelineItem, opened: ReadonlyMap<string, unknown>): string {
  if (isBlank(item)) return "";
  const { body, position } = item;
  if (!FOLDS.has(body.kind)) return rowText(body, true);
  // The key of its `Fold`.
  return rowText(body, (opened.get(`${position}:${body.kind}`) as boolean | undefined) ?? startsOpen(body));
}

/** The row of the list that a place in the document is in. */
export function rowOf(list: HTMLElement, node: Node | null): number | undefined {
  const element = node instanceof Element ? node : node?.parentElement;
  return element && list.contains(element) ? positionOf(element) : undefined;
}

/** Without the line breaks at both ends. */
function trimmed(text: string): string {
  let from = 0;
  let to = text.length;
  while (text[from] === "\n") from++;
  while (to > from && text[to - 1] === "\n") to--;
  return text.slice(from, to);
}

/**
 * The text of a selection from one row to another, in the order of the rows: of the two end rows what
 * is selected, and what `text` gives of each row between them. `undefined`: the selection lies in one
 * row, or an end of it outside of the rows, and the browser copies it. Throws when a row is not there.
 */
export function selectedText(
  list: HTMLElement,
  selection: Selection,
  text: (position: number) => string | undefined,
): string | undefined {
  const { anchorNode, anchorOffset, focusNode, focusOffset } = selection;
  const ends = [rowOf(list, anchorNode), rowOf(list, focusNode)];
  const [anchor, focus] = ends;
  if (anchor === undefined || focus === undefined || anchor === focus) return undefined;
  const [first, last] = anchor < focus ? [anchor, focus] : [focus, anchor];
  const selected = selection.getRangeAt(0).cloneRange();
  // Only a selection gives its text as it stands on the screen: a range has no line breaks and no tabs.
  const part = (position: number) => {
    const box = list.querySelector(`[data-row="${position}"] [data-row-text]`);
    if (!box) throw new Error("The text of a selected row is not drawn");
    const inside = document.createRange();
    inside.selectNodeContents(box);
    if (selected.compareBoundaryPoints(Range.START_TO_START, inside) > 0)
      inside.setStart(selected.startContainer, selected.startOffset);
    if (selected.compareBoundaryPoints(Range.END_TO_END, inside) < 0)
      inside.setEnd(selected.endContainer, selected.endOffset);
    selection.setBaseAndExtent(inside.startContainer, inside.startOffset, inside.endContainer, inside.endOffset);
    return selection.toString();
  };
  const texts: string[] = [];
  try {
    texts.push(part(first));
    for (let position = first + 1; position < last; position++) {
      const between = text(position);
      if (between === undefined) throw new Error("A selected row is not held");
      texts.push(between);
    }
    texts.push(part(last));
  } finally {
    selection.setBaseAndExtent(anchorNode!, anchorOffset, focusNode!, focusOffset);
  }
  return texts.map(trimmed).filter(Boolean).join("\n\n");
}
