import type { syntaxTree } from "@codemirror/language";
import type { EditorState } from "@codemirror/state";
import { frontEnd } from "./markdown/front";

/** `@lezer/common` is not a package of the app: the tree is named through the one that gives it. */
type Tree = ReturnType<typeof syntaxTree>;
type Node = Tree["topNode"];

export interface Heading {
  level: 1 | 2 | 3 | 4 | 5 | 6;
  text: string;
  /** The first character of the heading block. */
  at: number;
}

const HEADING = /^(?:ATXHeading|SetextHeading)([1-6])$/;
/** Nodes that are formatting only. */
const MARKS = new Set(["HeaderMark", "EmphasisMark", "CodeMark", "StrikethroughMark", "HTMLTag", "Comment"]);
const WIKI = /\[\[([^[\]\n]+)\]\]/g;

/** The heading as it reads: its source without the formatting marks. */
function plain(state: EditorState, heading: Node): string {
  const hidden: [number, number][] = [];
  const code: [number, number][] = [];
  const walk = (node: Node) => {
    const parent = node.parent?.name;
    if (node.name === "InlineCode") code.push([node.from, node.to]);
    if (MARKS.has(node.name)) hidden.push([node.from, node.to]);
    else if (node.name === "Escape") hidden.push([node.from, node.from + 1]);
    else if (node.name === "Link" || node.name === "Image") {
      // `[2]` alone is text; marks go only when the link says where it leads.
      const end = node.getChildren("LinkMark")[1];
      if (end && (node.getChild("URL") || node.getChild("LinkLabel"))) {
        hidden.push([node.from, node.getChildren("LinkMark")[0]!.to], [end.from, node.to]);
      }
    } else if (parent === "Autolink" && node.name === "LinkMark") hidden.push([node.from, node.to]);
    for (let child = node.firstChild; child; child = child.nextSibling) walk(child);
  };
  walk(heading);
  const source = state.sliceDoc(heading.from, heading.to);
  // The daemon's wiki links show the name after `|`, or the note.
  for (const match of source.matchAll(WIKI)) {
    const from = heading.from + match.index;
    const to = from + match[0].length;
    if (source[match.index - 1] === "!" || code.some(([a, b]) => from < b && to > a)) continue;
    const inner = match[1]!;
    const bar = inner.indexOf("|");
    if (bar < 0) hidden.push([from, from + 2]);
    else if (inner.slice(bar + 1).trim()) hidden.push([from, from + 3 + bar]);
    else hidden.push([from, from + 2], [from + 2 + bar, to - 2]);
    hidden.push([to - 2, to]);
  }
  hidden.sort((a, b) => a[0] - b[0]);
  let text = "";
  let at = heading.from;
  for (const [from, to] of hidden) {
    if (from > at) text += state.sliceDoc(at, from);
    at = Math.max(at, to);
  }
  text += state.sliceDoc(at, heading.to);
  return text.replace(/\s+/g, " ").trim();
}

/** The top-level headings in order; none inside the front matter. */
export function headings(state: EditorState, tree: Tree): Heading[] {
  const body = frontEnd(state.doc);
  const found: Heading[] = [];
  for (let node = tree.topNode.firstChild; node; node = node.nextSibling) {
    const level = HEADING.exec(node.name)?.[1];
    if (level && node.from >= body)
      found.push({ level: Number(level) as Heading["level"], text: plain(state, node), at: node.from });
  }
  return found;
}

const same = (text: string) => text.replace(/\s+/g, " ").trim().toLowerCase();
const slug = (text: string) =>
  same(text)
    .replace(/[^\p{L}\p{M}\p{N}\p{Pc} -]/gu, "")
    .replace(/ /g, "-");

/** The heading a link names after `#`: by its text, else by its GitHub name (the second one has `-1`). */
export function findHeading(list: readonly Heading[], wanted: string): Heading | undefined {
  const text = same(wanted);
  const written = list.find((heading) => same(heading.text) === text);
  if (written) return written;
  const used = new Set<string>();
  return list.find((heading) => {
    const base = slug(heading.text);
    let name = base;
    for (let n = 1; used.has(name); n += 1) name = `${base}-${n}`;
    used.add(name);
    return name === text;
  });
}
