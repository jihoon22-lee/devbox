/** Opens the links of a note: from the bubble under the one the cursor is in, and by a press on one. */
import { completionStatus } from "@codemirror/autocomplete";
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import { EditorSelection, type EditorState, type Extension, StateEffect } from "@codemirror/state";
import { type EditorView, showTooltip, type Tooltip, type TooltipView } from "@codemirror/view";
import { type DevboxLink, devboxHref, readDevboxLink } from "../devboxLinks";
import { followable, type NoteLink } from "../linkTarget";
import { frontEnd } from "../markdown/front";
import type { SyntaxNode } from "../markdown/language";
import { front } from "./front";
import { bubble, field, handlers, noteHost, on, whenReleased } from "./guard";
import { held } from "./held";
import { addressOf, asks, isBare } from "./marks";
import { placed } from "./touch";

export type TextLink = NoteLink | { kind: "web"; href: string } | { kind: "devbox"; link: DevboxLink };

/** A link as it is written. */
interface Written {
  from: number;
  to: number;
  /** What the screen shows for it, when that is what is written: other texts have marks in them that are hidden. */
  text?: string;
  href?: string;
  /** Without `href`: the name of a reference definition that gives it. */
  label?: string;
  /** What a wiki link leads to when no definition has its name. */
  wiki?: string;
}

const NAMED: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"' };
/** An address without what Markdown needs around and in it: `<a b>` is `a b`, `\_` is `_` and `&amp;` is `&`. */
const plain = (href: string) =>
  href
    .replace(/^<(.*)>$/s, "$1")
    .replace(
      /\\([!-/:-@[-`{-~])|&(?:(amp|lt|gt|quot)|#(\d{1,7})|#[xX]([\da-fA-F]{1,6}));/g,
      (_, escaped?: string, name?: string, decimal?: string, hex?: string) => {
        if (escaped ?? name) return escaped ?? NAMED[name ?? ""] ?? "";
        const code = decimal ? Number(decimal) : Number.parseInt(hex ?? "", 16);
        // What is no character, as Markdown has it.
        const none = !code || code > 0x10ffff || (code >= 0xd800 && code < 0xe000);
        return none ? "\ufffd" : String.fromCodePoint(code);
      },
    );

const read = (state: EditorState, node: SyntaxNode): Written | undefined => {
  const { name, from, to } = node;
  if (name === "WikiLink") {
    const label = state.sliceDoc(from + 2, to - 2);
    const [wiki = "", alias] = label.split(/\|(.*)/s, 2);
    return { from, to, text: alias?.trim() ? undefined : wiki, label, wiki };
  }
  const slice = (part: SyntaxNode) => state.sliceDoc(part.from, part.to);
  if (name === "URL" && isBare(node)) {
    const href = slice(node);
    // With a hidden mark in it, what follows up to the next blank looks like a part of the address.
    const goesOn = /^\S*[\\*_~`[]/.test(state.sliceDoc(to, to + 300));
    return /^https?:/i.test(href) ? { from, to, text: goesOn ? undefined : href, href } : undefined;
  }
  // The document is also an ancestor of the cursor. Asking it for marks visits every block.
  if (name !== "Link") return undefined;
  const [opening, closing] = node.getChildren("LinkMark");
  if (!opening || !closing) return undefined;
  const url = addressOf(node);
  if (url) return { from, to, href: plain(slice(url)) };
  const reference = node.getChild("LinkLabel");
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

/** What the note defines `label` to be (`[label]: …`). Goes through the whole note: only for a move or a press. */
function defined(state: EditorState, label: string): string | undefined {
  const wanted = nameOf(label);
  let from = 0;
  for (const text of state.doc.iterLines()) {
    const line = from;
    from += text.length + 1;
    if (!text.includes("]:")) continue;
    const [, before = "", name] = /^([^[]*)\[((?:[^[\]\\]|\\.)+)\]:/.exec(text) ?? [];
    if (name === undefined || nameOf(name) !== wanted) continue;
    const at = line + before.length;
    const tree = ensureSyntaxTree(state, Math.min(state.doc.length, from), 200) ?? syntaxTree(state);
    for (let node: SyntaxNode | null = tree.resolveInner(at, 1); node; node = node.parent) {
      const url = node.name === "LinkReference" && node.from === at && node.getChild("URL");
      if (url) return plain(state.sliceDoc(url.from, url.to));
    }
  }
  return undefined;
}

const openable = (link: NoteLink) => (followable(link) ? link : null);

/** The name of the host, with what stands in front of it and its port. */
const AUTHORITY = /^https?:\/\/([^/?#]*)/i;
/** The web address `href`. When the browser goes to another host than it looks like, as the browser reads it. */
function web(href: string): TextLink | null {
  let url: URL;
  try {
    url = new URL(href);
  } catch {
    return null;
  }
  // Compared at its place: the path may name the host as well. A `\` is a `/` for the browser, and characters
  // that are not seen can turn the others around.
  const looks = `@${AUTHORITY.exec(href)?.[1]}`.endsWith(`@${url.host}`) && !/[\\\p{C}]/u.test(href);
  return { kind: "web", href: looks ? href : url.href };
}

/** Where an address leads; null when it is nothing that can be opened. */
function address(href: string): TextLink | null {
  if (AUTHORITY.test(href)) return web(href);
  const devbox = readDevboxLink(href);
  return devbox ? { kind: "devbox", link: devbox } : openable({ kind: "md", href });
}

/** Where the link leads. What a definition gives wins over the note of that name, as in what is read. */
function target(state: EditorState, { href, label, wiki }: Written): TextLink | null {
  const given = href ?? (label === undefined ? undefined : defined(state, label));
  if (given !== undefined) return address(given);
  return wiki === undefined ? null : openable({ kind: "wiki", target: wiki });
}

interface Found {
  from: number;
  to: number;
  link: TextLink;
  text?: string;
}
/** The link that `pos` touches, first the one on its `side`. */
export function linkAt(state: EditorState, pos: number, side: -1 | 1 = -1): Found | null {
  const found = written(state, pos, side);
  const link = found && target(state, found);
  return link ? { from: found.from, to: found.to, link, text: found.text } : null;
}

const SHOWN = 120;
function shown(link: TextLink): string {
  if (link.kind === "wiki") return link.target.trim();
  return link.kind === "devbox" ? devboxHref(link.link) : link.href;
}
/** What the bubble says. Where a web address goes is at the end of its host, so that is not what is cut. */
function said(link: TextLink): string {
  const text = shown(link);
  if (text.length <= SHOWN) return text;
  const [host = ""] = (link.kind === "web" && AUTHORITY.exec(text)) || [];
  return host.length < SHOWN ? `${text.slice(0, SHOWN - 1)}…` : `…${host.slice(2 - SHOWN)}…`;
}
/** The same for two links that lead to the same. */
const leadsTo = (link: TextLink | null) => (link ? `${link.kind} ${shown(link)}` : "");

/**
 * What a press has found for the link the cursor is in: the definition of a name, looked for only then. It
 * opens at the next press, once the bubble has shown it.
 */
const resolved = StateEffect.define<TextLink | null>();

function draw(view: EditorView, link: TextLink): TooltipView {
  const dom = document.createElement("div");
  dom.className = "cm-note-bubble";
  const target = document.createElement("span");
  target.textContent = said(link);
  const open = document.createElement("button");
  open.type = "button";
  open.textContent = "열기";
  dom.append(target, open);
  const ends = [
    // The cursor stays in the text: without it the bubble is not seen.
    on(view, dom, "mousedown", (event) => event.preventDefault()),
    on<MouseEvent>(view, open, "click", ({ detail }) => {
      // The second press of a double click has not seen what the first one found.
      if (detail > 1) return;
      const { state } = view;
      const now = linkAt(state, state.selection.main.head)?.link ?? null;
      if (leadsTo(now) === leadsTo(link)) return state.facet(noteHost)?.follow(link);
      // No bubble will be left to have the keys.
      if (!now) view.focus();
      view.dispatch({ effects: resolved.of(now) });
    }),
    on<KeyboardEvent>(view, open, "keydown", (event) => {
      if (event.key === "Enter" && event.repeat) event.preventDefault();
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      view.focus();
    }),
  ];
  return {
    dom,
    // The one it takes the place of is still there, and may have been pressed with a key.
    mount() {
      if (view.dom.querySelector(".cm-note-bubble button:focus")) open.focus({ preventScroll: true });
    },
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

/** The bubble for `link`. The same object for the same target, or CodeMirror draws another one. */
function pointing(
  state: EditorState,
  { from, to: pos, label }: Written,
  link: TextLink | null,
  before: Opening,
): Opening {
  const text = state.sliceDoc(from, pos);
  const leads = leadsTo(link);
  if (!link) return { text, leads, tip: null };
  if (before.tip && leads === before.leads) return { text, leads, label, tip: before.tip };
  return { text, leads, label, tip: { pos, above: false, create: bubble((view) => draw(view, link)) } };
}

/** `search`: the cursor has moved. A key or a new tree comes often and must not go through the whole note. */
function opening(state: EditorState, before: Opening, search: boolean): Opening {
  const { main, ranges } = state.selection;
  const cursor = ranges.length === 1 && main.empty && state.field(placed, false) !== false;
  const found = cursor && written(state, main.head, -1);
  if (!found) return NONE;
  const { href, label, wiki, to: pos } = found;
  const text = state.sliceDoc(found.from, pos);
  const tip = before.tip && before.tip.pos !== pos ? { ...before.tip, pos } : before.tip;
  if (text === before.text) return before.tip === tip ? before : { ...before, tip };
  // The next move of the cursor looks for the definition.
  if (href === undefined && wiki === undefined && !search)
    return tip && before.label === label ? { ...before, text, tip } : NONE;
  // Whether a wiki link has a definition is asked when it is pressed.
  const link = target(state, wiki === undefined ? found : { ...found, label: undefined });
  return pointing(state, found, link, { ...before, tip });
}

const bubbles = field<Opening>({
  create: (state) => opening(state, NONE, true),
  update(value, tr) {
    if (tr.state.field(held, false)) return NONE;
    if (tr.isUserEvent("input.type.compose")) return HELD;
    const parsed = syntaxTree(tr.state) !== syntaxTree(tr.startState);
    const same = !tr.docChanged && !tr.selection && !asks(tr) && (!parsed || value === HELD);
    let now = same ? value : opening(tr.state, value, !tr.docChanged && (!!tr.selection || asks(tr)));
    for (const effect of tr.effects) {
      if (!effect.is(resolved)) continue;
      const found = written(tr.state, tr.newSelection.main.head, -1);
      if (found) now = pointing(tr.state, found, effect.value, now);
    }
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

/** The link whose letters are under the pointer, and a place there that belongs to no other link. */
function under(view: EditorView, event: MouseEvent): (Found & { at: number }) | null {
  if (!(event.target instanceof Element && event.target.closest(".cm-note-link"))) return null;
  const { pos, assoc } = view.posAndSideAtCoords({ x: event.clientX, y: event.clientY }, false);
  const found = linkAt(view.state, pos, assoc);
  return found && { ...found, at: Math.max(found.from + 1, Math.min(pos, found.to)) };
}

/** Whether the screen says where the link leads: its own text, or the bubble under it. */
function told(view: EditorView, { link, text, to }: Found): boolean {
  if (text?.trim() === shown(link)) return true;
  const { leads, tip, covered } = view.state.field(bubbles);
  return !!tip && tip.pos === to && !covered && leads === leadsTo(link) && view.dom.contains(view.root.activeElement);
}

const presses = handlers({
  mousedown(event, view) {
    const { button, detail, ctrlKey, shiftKey, altKey, metaKey } = event;
    if (button !== 0 || detail > 1 || shiftKey || altKey || metaKey) return false;
    const pressed = (ctrlKey || view.state.readOnly) && under(view, event);
    if (!pressed) return false;
    const opens = told(view, pressed);
    whenReleased(view, (up) => {
      const released = up.type === "mouseup" && under(view, up);
      if (!released || released.from !== pressed.from || released.to !== pressed.to) return;
      // In a note that is only read a drag selects.
      if (!ctrlKey && !view.state.selection.main.empty) return;
      const { link, at } = released;
      if (opens && leadsTo(link) === leadsTo(pressed.link)) return view.state.facet(noteHost)?.follow(link);
      view.focus();
      view.dispatch({ selection: { anchor: at }, effects: resolved.of(link), userEvent: "select.pointer" });
    });
    // With Ctrl the cursor stays where it is.
    return ctrlKey;
  },
});

export const links: Extension = [bubbles, presses];
