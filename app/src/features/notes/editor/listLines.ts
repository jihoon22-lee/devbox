/** What a line of a list or a quote begins with, and how far its text is indented for it. */
import type { Line, Text } from "@codemirror/state";
import type { SyntaxNode } from "../markdown/language";
import { columnOf, gapEnd } from "./touch";

/** `indent`: the blanks in front of a mark, or of a line of an item below its first one. */
export type StartKind = "quote" | "indent" | "bullet" | "number" | "task";
export interface Start {
  kind: StartKind;
  from: number;
  /** Behind the blanks that belong to it. The next one begins here. */
  to: number;
  /** Where the mark itself ends. */
  end: number;
  /** The `[` of a task. */
  box?: number;
}
export interface LineStart {
  starts: Start[];
  /** Columns in front of the text, each as wide as one mark. */
  columns: number;
  /** The marks on this line that fill such a column. */
  marks: number;
  /** For each quote around the line, the columns in front of it. */
  quotes: number[];
}

export const isContainer = (name: string): boolean => name === "Blockquote" || name === "ListItem";
const isBlank = (char: string | undefined) => char === " " || char === "\t";
const afterBlanks = (text: string, at: number) => {
  let end = at;
  while (isBlank(text[end])) end++;
  return end;
};

/** Nobody nests lists this deep, but one line of `- - - …` can. What is deeper stays as it is written. */
const DEEPEST = 100;

/** Reads the lines of one note. The nodes given for a line are the quotes and items around it, outermost first. */
export class LineStarts {
  private readonly widths = new Map<number, number>();
  constructor(private readonly doc: Text) {}

  read(line: Line, around: readonly SyntaxNode[]): LineStart {
    const containers = around.slice(0, DEEPEST);
    const { starts } = this.starts(line, containers);
    const quotes: number[] = [];
    let columns = 0;
    for (const node of containers) {
      if (node.name === "Blockquote") quotes.push(columns);
      // A box behind a number has a column of its own.
      else columns += node.parent?.name === "OrderedList" && node.getChild("Task") ? 2 : 1;
    }
    const marks = starts.filter(({ kind }) => kind === "bullet" || kind === "number" || kind === "task").length;
    return { starts, columns, marks, quotes };
  }

  /** `column`: where the containers end. A tab can reach beyond it. */
  private starts(line: Line, containers: readonly SyntaxNode[]): { starts: Start[]; column: number } {
    const { text } = line;
    const starts: Start[] = [];
    let at = 0;
    let column = 0;
    const add = (kind: StartKind, end: number, to = end, box?: number) => {
      const last = starts.at(-1);
      // The blanks for several items are one stretch.
      if (kind === "indent" && last?.kind === "indent") last.to = last.end = line.from + to;
      else if (to > at) starts.push({ kind, from: line.from + at, end: line.from + end, to: line.from + to, box });
      at = to;
      column = Math.max(column, columnOf(text, at));
    };
    for (const node of containers) {
      if (node.name === "Blockquote") {
        const mark = afterBlanks(text, at);
        // A line that goes on without the mark: nothing of what is inside the quote stands on it.
        if (text[mark] !== ">" || columnOf(text, mark) - column > 3) break;
        add("quote", mark + 1, isBlank(text[mark + 1]) ? mark + 2 : mark + 1);
        continue;
      }
      const mark = node.getChild("ListMark");
      if (!mark) break;
      const task = node.getChild("Task")?.getChild("TaskMarker");
      const box = task && task.from >= line.from && task.to <= line.to ? task : undefined;
      const boxEnd = box ? box.to - line.from : 0;
      const behindBox = isBlank(text[boxEnd]) ? boxEnd + 1 : boxEnd;
      if (mark.from >= line.from && mark.from <= line.to) {
        const end = mark.to - line.from;
        add("indent", mark.from - line.from);
        const ordered = node.parent?.name === "OrderedList";
        if (box && !ordered) add("task", boxEnd, behindBox, box.from);
        else add(ordered ? "number" : "bullet", end, gapEnd(text, end));
      } else {
        const end = column + this.width(node, mark);
        let to = at;
        while (isBlank(text[to]) && columnOf(text, to) < end) to++;
        // Less than that: a line that goes on with the paragraph wherever it begins.
        const lazy = columnOf(text, to) < end;
        add("indent", to);
        if (lazy) break;
        column = end;
      }
      if (box && line.from + at === box.from) add("task", boxEnd, behindBox, box.from);
    }
    return { starts, column };
  }

  /** The columns from where the item stands to its text: so far its further lines are indented. */
  private width(node: SyntaxNode, mark: SyntaxNode): number {
    const known = this.widths.get(mark.from);
    if (known !== undefined) return known;
    const line = this.doc.lineAt(mark.from);
    const around: SyntaxNode[] = [];
    for (let outer = node.parent; outer; outer = outer.parent) if (isContainer(outer.name)) around.unshift(outer);
    const { text } = line;
    const end = mark.to - line.from;
    const gap = gapEnd(text, end);
    const { column } = this.starts(line, around);
    const width = (gap === text.length ? columnOf(text, end) + 1 : columnOf(text, gap)) - column;
    this.widths.set(mark.from, width);
    return width;
  }
}
