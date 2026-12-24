// Colours the code of an answer with the editor's languages and table, without an editor.
import { type Parser, type Tree, TreeFragment } from "@lezer/common";
import { highlightTree, tagHighlighter, tags } from "@lezer/highlight";
import type { CSSProperties } from "react";
import { loadLanguage } from "../../../../ui/code/languages";
import { codeColors } from "../../../../ui/code/theme";

/** Lines from here on, and lines longer than this, stay without colour. */
const LINES = 5000;
const LINE = 10_000;

const colors = [
  ...codeColors,
  { name: "inserted", tag: tags.inserted, style: { color: "var(--ok)" } },
  { name: "deleted", tag: tags.deleted, style: { color: "var(--danger)" } },
];
const highlighter = tagHighlighter(colors.map(({ name, tag }) => ({ tag, class: `tok-${name}` })));
const styles = new Map(colors.map(({ name, style }) => [`tok-${name}`, style]));

export function tokenStyle(classes: string): CSSProperties {
  return Object.assign({}, ...classes.split(" ").map((each) => styles.get(each)));
}

/** By the name, then as the extension of a file: `rs`, `py`. */
export async function codeParser(name: string): Promise<Parser | null> {
  const language = (await loadLanguage(name)) ?? (name ? await loadLanguage(`x.${name}`) : null);
  return language?.language.parser ?? null;
}

/** `before` is an earlier parse of the start of this code. */
export function parseCode(parser: Parser, code: string, before?: { code: string; tree: Tree }): Tree {
  if (!before || !code.startsWith(before.code)) return parser.parse(code);
  // The last line may go on.
  const same = before.code.lastIndexOf("\n") + 1;
  const fragments = TreeFragment.applyChanges(TreeFragment.addTree(before.tree), [
    { fromA: same, toA: before.code.length, fromB: same, toB: code.length },
  ]);
  return parser.parse(code, fragments);
}

export type Segment = string | { text: string; classes: string };

/** What the parser gets of a long code. */
export function colouredPart(code: string): string {
  let end = -1;
  for (let line = 0; line < LINES; line++) {
    end = code.indexOf("\n", end + 1);
    if (end < 0) return code;
  }
  return code.slice(0, end);
}

/** The lines of `code` from `from` to `to`, cut into coloured and plain runs. */
export function paint(tree: Tree, code: string, from: number, to: number): Segment[] {
  const out: Segment[] = [];
  let done = from;
  const colour = (start: number, end: number) => {
    if (end <= start) return;
    highlightTree(
      tree,
      highlighter,
      (a, b, classes) => {
        if (a > done) out.push(code.slice(done, a));
        out.push({ text: code.slice(a, b), classes });
        done = b;
      },
      start,
      end,
    );
  };
  let start = from;
  for (let at = from; at < to; ) {
    const newline = code.indexOf("\n", at);
    const end = newline < 0 || newline >= to ? to : newline;
    if (end - at > LINE) {
      colour(start, at);
      start = end;
    }
    at = end + 1;
  }
  colour(start, Math.min(to, tree.length));
  if (done < to) out.push(code.slice(done, to));
  return out;
}
