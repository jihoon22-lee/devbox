// Colours the code of an answer with the editor's languages and table, without an editor.
import { type Parser, type Tree, TreeFragment } from "@lezer/common";
import { highlightTree, tagHighlighter, tags } from "@lezer/highlight";
import type { CSSProperties } from "react";
import { loadLanguage } from "../../../../ui/code/languages";
import { tokenColors } from "../../../../ui/code/theme";
import { hasPrefix, own } from "./own";

/** The parser gets no more than this: from the first line past a limit on, the code stays without colour. */
const LINES = 5000;
const LINE = 10_000;
const CHARS = 200_000;

const colors = [
  ...tokenColors,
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
  if (before?.code === code) return before.tree;
  if (!before || !hasPrefix(code, before.code)) return parser.parse(code);
  // The last line may go on.
  const same = before.code.lastIndexOf("\n") + 1;
  const fragments = TreeFragment.applyChanges(TreeFragment.addTree(before.tree), [
    { fromA: same, toA: before.code.length, fromB: same, toB: code.length },
  ]);
  return parser.parse(code, fragments);
}

export type Segment = string | { text: string; classes: string };

/** What the parser gets of the code: its lines up to the limits. */
export function colouredPart(code: string): string {
  let start = 0;
  for (let line = 0; line < LINES; line++) {
    const newline = code.indexOf("\n", start);
    const end = newline < 0 ? code.length : newline;
    if (end - start > LINE || end > CHARS) break;
    if (newline < 0) return code;
    start = end + 1;
  }
  // A reused capped prefix must not hold the whole code as it stood when the limit was reached.
  return own(code.slice(0, Math.max(0, start - 1)));
}

/** The code from `from` to `to`, cut into coloured and plain runs. The tree may end before `to`. */
export function paint(tree: Tree, code: string, from: number, to: number): Segment[] {
  const out: Segment[] = [];
  const part = own(code.slice(from, to));
  const cut = (a: number, b: number) => part.slice(a - from, b - from);
  let done = from;
  const end = Math.min(to, tree.length);
  if (end > from)
    highlightTree(
      tree,
      highlighter,
      (a, b, classes) => {
        if (a > done) out.push(cut(done, a));
        out.push({ text: cut(a, b), classes });
        done = b;
      },
      from,
      end,
    );
  if (done < to) out.push(cut(done, to));
  return out;
}
