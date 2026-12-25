/** Opens the links of a note: from the bubble under the one the cursor is in, and by a press on one. */
import { completionStatus } from "@codemirror/autocomplete";
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import { EditorSelection, type EditorState, type Extension } from "@codemirror/state";
import { type EditorView, showTooltip, type Tooltip, type TooltipView } from "@codemirror/view";
import { type DevboxLink, devboxHref, readDevboxLink } from "../devboxLinks";
import { followable, type NoteLink } from "../linkTarget";
import { frontEnd } from "../markdown/front";
import type { SyntaxNode } from "../markdown/language";
import { front } from "./front";
import { bubble, field, handlers, noteHost, on, whenReleased } from "./guard";
import { addressOf, asks, isBare } from "./marks";
import { placed } from "./touch";

export type TextLink = NoteLink | { kind: "web"; href: string } | { kind: "devbox"; link: DevboxLink };

/** A link as it is written. */
interface Written {
  from: number;
  to: number;
  href?: string;
  /** Without `href`: the name of a reference definition that gives it. */
  label?: string;
  /** What a wiki link leads to when no definition has its name. */
  wiki?: string;
}

const read = (state: EditorState, node: SyntaxNode): Written | undefined => {
  const { name, from, to } = node;
  if (name === "WikiLink") {
    const label = state.sliceDoc(from + 2, to - 2);
    return { from, to, label, wiki: label.split("|", 1)[0] };
  }
  const slice = (part: SyntaxNode) => state.sliceDoc(part.from, part.to);
  if (name === "URL" && isBare(node)) {
    const href = slice(node);
    return /^https?:/i.test(href) ? { from, to, href } : undefined;
  }
  if (name !== "Link") return undefined;
  const url = addressOf(node);
  if (url) return { from, to, href: slice(url) };
  const reference = node.getChild("LinkLabel");
  const [opening, closing] = node.getChildren("LinkMark");
  if (!opening || !closing) return undefined;
  const label = (reference && slice(reference).slice(1, -1).trim()) || state.sliceDoc(opening.to, closing.from);
  // `[^1]` is a footnote.
  return label.startsWith("^") ? undefined : { from, to, label };
};

/**
 * The link that `pos` touches, first the one on its `side`. Of two in one another it is the outer one, unless
 * that has no address in the text: then the inner one is what is seen as a link.
 */
function written(state: EditorState, pos: number, side: -1 | 1): Written | undefined {
  if (pos < (state.field(front, false) ?? frontEnd(state.doc))) return undefined;
  for (const towards of [side, -side] as (-1 | 1)[]) {
    let found: Written | undefined;
    for (let node: SyntaxNode | null = syntaxTree(state).resolveInner(pos, towards); node; node = node.parent) {
      if (node.name === "FencedCode") return undefined;
      const outer = read(state, node);
      if (outer && (!found || outer.href !== undefined)) found = outer;
    }
    if (found) return found;
  }
  return undefined;
}

const nameOf = (label: string) => label.trim().replace(/\s+/g, " ").toLowerCase();

/** What the note defines `label` to be (`[label]: …`). Goes through the whole note, so never at each key. */
function defined(state: EditorState, label: string): string | undefined {
  const wanted = nameOf(label);
  let from = 0;
  for (const text of state.doc.iterLines()) {
    const [, before = "", name] = /^([^[]*)\[((?:[^[\]\\]|\\.)+)\]:/.exec(text) ?? [];
    const at = from + before.length;
    from += text.length + 1;
    if (name === undefined || nameOf(name) !== wanted) continue;
    const tree = ensureSyntaxTree(state, Math.min(state.doc.length, from), 200) ?? syntaxTree(state);
    for (let node: SyntaxNode | null = tree.resolveInner(at, 1); node; node = node.parent) {
      const url = node.name === "LinkReference" && node.from === at && node.getChild("URL");
      if (url) return state.sliceDoc(url.from, url.to);
    }
  }
  return undefined;
}

const openable = (link: NoteLink) => (followable(link) ? link : null);

/** Where an address leads; null when it is nothing that can be opened. */
function address(href: string): TextLink | null {
  const plain = href.replace(/^<(.*)>$/s, "$1").replace(/\\([!-/:-@[-`{-~])/g, "$1");
  if (/^https?:\/\//i.test(plain)) return { kind: "web", href: plain };
  const devbox = readDevboxLink(plain);
  return devbox ? { kind: "devbox", link: devbox } : openable({ kind: "md", href: plain });
}

/** Where the link leads. What a definition gives wins over the note of that name, as in what is read. */
function target(state: EditorState, { href, label, wiki }: Written): TextLink | null {
  const given = href ?? (label === undefined ? undefined : defined(state, label));
  if (given !== undefined) return address(given);
  return wiki === undefined ? null : openable({ kind: "wiki", target: wiki });
}

/** The link that `pos` touches, first the one on its `side`. */
export function linkAt(
  state: EditorState,
  pos: number,
  side: -1 | 1 = -1,
): { from: number; to: number; link: TextLink } | null {
  const found = written(state, pos, side);
  const link = found && target(state, found);
  return link ? { from: found.from, to: found.to, link } : null;
}

const SHOWN = 120;
function shown(link: TextLink): string {
  if (link.kind === "wiki") return link.target.trim();
  return link.kind === "devbox" ? devboxHref(link.link) : link.href;
}

function draw(view: EditorView, link: TextLink): TooltipView {
  const dom = document.createElement("div");
  dom.className = "cm-note-bubble";
  const target = document.createElement("span");
  const text = shown(link);
  target.textContent = text.length > SHOWN ? `${text.slice(0, SHOWN - 1)}…` : text;
  const open = document.createElement("button");
  open.type = "button";
  open.textContent = "열기";
  dom.append(target, open);
  const ends = [
    // The cursor stays in the text.
    on(view, open, "mousedown", (event) => event.preventDefault()),
    on(view, open, "click", () => {
      const { state } = view;
      // Asked again: only now a wiki link is looked for among the definitions of the note.
      state.facet(noteHost)?.follow(linkAt(state, state.selection.main.head)?.link ?? link);
    }),
    on<KeyboardEvent>(view, open, "keydown", (event) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      view.focus();
    }),
  ];
  return {
    dom,
    // Under the last row of the link, from where the link begins there.
    getCoords(pos) {
      const end = view.coordsAtPos(pos, -1);
      if (!end) return { left: 0, right: 0, top: 0, bottom: 0 };
      const row = view.moveToLineBoundary(EditorSelection.cursor(pos, -1), false).head;
      const begin = view.coordsAtPos(Math.max(row, written(view.state, pos, -1)?.from ?? pos), 1);
      return { ...end, left: begin?.left ?? end.left };
    },
    destroy() {
      for (const off of ends) off();
    },
  };
}

interface Opening {
  /** The link as it is written; another cursor or key in it changes nothing here. */
  text: string;
  /** Where it leads, to tell one target from another. */
  leads: string;
  /** The definition that gives this. */
  label?: string;
  tip: Tooltip | null;
  /** The list of completions has this place. */
  covered?: boolean;
}
const NONE: Opening = { text: "", leads: "", tip: null };
/** The same while a word is composed, until something says that it is over. */
const HELD: Opening = { ...NONE };

/** `typed`: the text has changed, so this runs at each key and must not go through the whole note. */
function opening(state: EditorState, before: Opening, typed: boolean): Opening {
  const { main, ranges } = state.selection;
  const cursor = ranges.length === 1 && main.empty && state.field(placed, false) !== false;
  const found = cursor && written(state, main.head, -1);
  if (!found) return NONE;
  const { href, label, wiki, to: pos } = found;
  const text = state.sliceDoc(found.from, pos);
  // The same object for the same target: CodeMirror draws another one anew.
  const moved = ({ tip }: Opening) => (!tip || tip.pos === pos ? tip : { ...tip, pos });
  if (text === before.text) return before.tip === moved(before) ? before : { ...before, tip: moved(before) };
  const named = href === undefined && wiki === undefined;
  // The next move of the cursor looks for the definition.
  if (named && typed) return before.tip && before.label === label ? { ...before, text, tip: moved(before) } : NONE;
  // Whether a wiki link has a definition is asked when it is pressed.
  const link = target(state, wiki === undefined ? found : { ...found, label: undefined });
  if (!link) return { text, leads: "", tip: null };
  const leads = `${link.kind} ${shown(link)}`;
  if (leads === before.leads) return { text, leads, label, tip: moved(before) };
  return { text, leads, label, tip: { pos, above: false, create: bubble((view) => draw(view, link)) } };
}

const bubbles = field<Opening>({
  create: (state) => opening(state, NONE, false),
  update(value, tr) {
    if (tr.isUserEvent("input.type.compose")) return HELD;
    const parsed = syntaxTree(tr.state) !== syntaxTree(tr.startState);
    const same = !tr.docChanged && !tr.selection && !asks(tr) && (!parsed || value === HELD);
    const now = same ? value : opening(tr.state, value, tr.docChanged);
    if (!now.tip) return now;
    // Two popups at one place are piled up. A list comes a moment after the key, and often none does: until
    // then a bubble that is there stays, and a new one waits.
    const status = completionStatus(tr.state);
    const waits = value.covered || now.tip.create !== value.tip?.create;
    const covered = status === "active" || (status === "pending" && waits);
    return covered === !!now.covered ? now : { ...now, covered };
  },
  empty: NONE,
  moved: () => NONE,
  provide: (own) => showTooltip.from(own, ({ tip, covered }) => (covered ? null : tip)),
});

/** The link whose letters are under the pointer. */
function under(view: EditorView, event: MouseEvent) {
  if (!(event.target instanceof Element && event.target.closest(".cm-note-link"))) return null;
  const { pos, assoc } = view.posAndSideAtCoords({ x: event.clientX, y: event.clientY }, false);
  return linkAt(view.state, pos, assoc);
}

const presses = handlers({
  mousedown(event, view) {
    const { button, detail, ctrlKey, shiftKey, altKey, metaKey } = event;
    if (button !== 0 || detail > 1 || shiftKey || altKey || metaKey) return false;
    const pressed = (ctrlKey || view.state.readOnly) && under(view, event);
    if (!pressed) return false;
    whenReleased(view, (up) => {
      const released = up.type === "mouseup" && under(view, up);
      if (!released) return;
      if (released.from !== pressed.from || released.to !== pressed.to) return;
      // In a note that is only read a drag selects.
      if (ctrlKey || view.state.selection.main.empty) view.state.facet(noteHost)?.follow(released.link);
    });
    // With Ctrl the cursor stays where it is.
    return ctrlKey;
  },
});

export const links: Extension = [bubbles, presses];
