import { markdownLanguage } from "@codemirror/lang-markdown";
import { ensureSyntaxTree, language, type syntaxTree } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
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
function plain(state: EditorState, heading: Node, offset: number): string {
  const read = (from: number, to: number) => state.sliceDoc(offset + from, offset + to);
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
  const source = read(heading.from, heading.to);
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
    if (from > at) text += read(at, from);
    at = Math.max(at, to);
  }
  text += read(at, heading.to);
  return text.replace(/\s+/g, " ").trim();
}

/**
 * The top-level headings in order; none inside the front matter. `offset` is where in the note the
 * parsed text of `tree` starts.
 */
export function headings(state: EditorState, tree: Tree, offset = 0): Heading[] {
  const body = frontEnd(state.doc);
  const found: Heading[] = [];
  for (let node = tree.topNode.firstChild; node; node = node.nextSibling) {
    const level = HEADING.exec(node.name)?.[1];
    const at = offset + node.from;
    if (level && at >= body)
      found.push({ level: Number(level) as Heading["level"], text: plain(state, node, offset), at });
  }
  return found;
}

/** A note and what is parsed of it for the outline, from the place `from`. */
export interface Body {
  note: EditorState;
  parsed: EditorState;
  from: number;
}

/**
 * The body is parsed alone, as the daemon renders it: a fence or comment left open in the front
 * matter must not take the headings below with it. Without front matter an editor's own state
 * serves, which has parsed a part already.
 */
export function bodyOf(note: EditorState): Body {
  const from = frontEnd(note.doc);
  const parsed =
    !from && note.facet(language)
      ? note
      : EditorState.create({ doc: note.doc.slice(from), extensions: markdownLanguage });
  return { note, parsed, from };
}

/** The headings of the note, or nothing when `limit` milliseconds do not reach the end; call again then. */
export function headingsWithin({ note, parsed, from }: Body, limit: number): Heading[] | undefined {
  const tree = ensureSyntaxTree(parsed, parsed.doc.length, limit);
  return tree ? headings(note, tree, from) : undefined;
}

/**
 * The heading that starts at `at`, parsing no further than a little past it. Nothing when none starts
 * there, or `limit` milliseconds do not reach it.
 */
export function headingAt({ note, parsed, from }: Body, at: number, limit: number): Heading | undefined {
  if (at < from || at >= note.doc.length) return undefined;
  // Past the line, so that an underline of a setext heading is read with it.
  const upto = Math.min(parsed.doc.length, parsed.doc.lineAt(at - from).to + 1000);
  const node = ensureSyntaxTree(parsed, upto, limit)?.topNode.childAfter(at - from);
  const level = node && node.from === at - from && HEADING.exec(node.name)?.[1];
  return level ? { level: Number(level) as Heading["level"], text: plain(note, node, from), at } : undefined;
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
