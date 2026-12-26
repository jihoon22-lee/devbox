/** The list of blocks to put in: behind a `/` that begins a line, and with a field to search in for [+]. */
import { isolateHistory } from "@codemirror/commands";
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import { type EditorState, type Extension, Prec, StateEffect, type Transaction } from "@codemirror/state";
import { EditorView, showTooltip, type Tooltip, type TooltipView } from "@codemirror/view";
import { closeSyllable, composing, heldSinceComposing, quiet, whenQuiet } from "../../documents/composition";
import { type BlockEntry, blockEntries } from "../blocks/entries";
import { insertable, lead, place, type Spot, whyNone } from "../blocks/insert";
import type { Refusal } from "../blocks/plan";
import { refused } from "../blocks/run";
import { searchEntries } from "../blocks/search";
import { summaryMarks } from "../blocks/summary";
import { around, unitAt } from "../blocks/unit";
import { defaultDefinition } from "../database/defaultDefinition";
import { validId } from "../database/ids";
import type { SyntaxNode } from "../markdown/language";
import { enterAt } from "./blocks";
import { textStart } from "./caret";
import { bodyStart, front } from "./front";
import { bubble, field, handlers, keys, later, noteHost, on, soon } from "./guard";
import { enterTable } from "./table/keys";

interface Menu {
  spot: Spot;
  query: string;
  /** The blocks that can stand there. */
  can: ReadonlySet<string>;
  /** Those of them that are found. */
  list: readonly BlockEntry[];
  index: number;
  /** Of the list in the page: another one each time, as two notes can be open side by side. */
  id: string;
  tip: Tooltip;
}
interface Slash {
  /** Without a match it is not seen, and goes on with the next letter. */
  menu: Menu | null;
  /** The last `/` that was typed. Any other one is only a letter, and so is one that Esc was pressed at. */
  own: number | null;
}

/** Opens the list with a field to search in. */
export const openInsert = StateEffect.define<Spot>();
/** Closes the list, with `true` for as long as its `/` is there. */
const close = StateEffect.define<boolean>();
const step = StateEffect.define<number>();
const search = StateEffect.define<string>();

/** What no block begins in, also where text by itself would not be in it. */
const NEVER =
  /^(?:FencedCode|CodeBlock|InlineCode|HTML|Comment|ProcessingInstruction|URL|Autolink|LinkReference|Table)/;
/** The parser may take so long when a `/` is typed. */
const WAIT = 50;

/** The `/word` in front of the cursor with nothing else on its line, or behind the marks of an item or a quote. */
function typedAt(state: EditorState, own: number): { from: number; to: number; query: string } | null {
  const { main, ranges } = state.selection;
  const line = state.doc.lineAt(own);
  const to = main.head;
  if (ranges.length > 1 || !main.empty || to <= own || to > line.to) return null;
  const [before, word, behind] = [
    line.text.slice(0, own - line.from),
    line.text.slice(own - line.from, to - line.from),
    line.text.slice(to - line.from),
  ];
  if (!/^\/[^\s/]{0,20}$/.test(word) || lead(before) === null || behind.trim()) return null;
  return { from: own, to, query: word.slice(1) };
}

/** Whether a block can begin at `from`: not in code, an address, a table and the like. */
function begins(state: EditorState, from: number): boolean {
  if (from < bodyStart(state)) return false;
  const tree = ensureSyntaxTree(state, state.doc.lineAt(from).to, WAIT) ?? syntaxTree(state);
  for (let node: SyntaxNode | null = tree.resolveInner(from, 1); node; node = node.parent)
    if (NEVER.test(node.name)) return false;
  return true;
}

/** Where the last `/` is that the user has typed. */
function ownSlash(own: number | null, tr: Transaction): number | null {
  // An undo of the block brings the `/` back.
  if (tr.isUserEvent("input.block")) return own === null ? null : tr.changes.mapPos(own, -1);
  let at = own === null ? null : tr.changes.mapPos(own, 1);
  if (tr.isUserEvent("input.type"))
    tr.changes.iterChanges((_from, _to, start, _end, text) => {
      const index = text.toString().lastIndexOf("/");
      if (index >= 0) at = start + index;
    });
  return at !== null && tr.newDoc.sliceString(at, at + 1) === "/" ? at : null;
}

const found = (query: string, can: ReadonlySet<string>) => searchEntries(query).filter(({ id }) => can.has(id));

/** Where the list stands. */
const posOf = (spot: Spot) => (spot.at === "below" ? spot.unit.to : spot.at === "line" ? spot.to : spot.from);

let lists = 0;
/** Null where nothing can stand. */
function opened(state: EditorState, spot: Spot, query: string, wait?: number): Menu | null {
  const can = insertable(state, spot, wait);
  if (!can.size) return null;
  // One `create` for one list: CodeMirror draws it once, whatever is typed.
  const tip: Tooltip = { pos: posOf(spot), above: false, strictSide: false, arrow: false, create: bubble(drawList) };
  return { spot, query, can, list: found(query, can), index: 0, id: `cm-note-blocks-${lists++}`, tip };
}

/** The list of the `/` after a change of the text or of the cursor. */
function followed(menu: Menu | null, own: number | null, tr: Transaction): Menu | null {
  const { state, changes } = tr;
  const typed = own === null ? null : typedAt(state, own);
  if (!typed) return null;
  // Undo can drop the menu while the typed slash survives. Escape forgets the slash itself.
  if (!menu?.list.length && !tr.isUserEvent("input.type") && !tr.isUserEvent("delete")) return null;
  const { from, to, query } = typed;
  const spot: Spot = { at: "slash", from, to };
  if (menu && menu.spot.at === "slash") {
    const was = menu.spot;
    let word = changes.mapPos(was.from, 1) === from;
    changes.iterChangedRanges((start, end) => {
      word &&= start > was.from && end <= was.to;
    });
    // Around the word all is as it was, and so is what can stand there.
    if (word && query === menu.query) return { ...menu, spot };
    if (word) return { ...menu, spot, query, list: found(query, menu.can), index: 0 };
  }
  return begins(state, from) ? opened(state, spot, query, WAIT) : null;
}

const none: Slash = { menu: null, own: null };
const slashField = field<Slash>({
  create: () => none,
  update(value, tr) {
    let { menu, own } = value;
    if (tr.docChanged) own = ownSlash(own, tr);
    if (tr.docChanged || tr.selection) {
      if (!menu || menu.spot.at === "slash") menu = followed(menu, own, tr);
      else if (tr.docChanged) menu = null;
    }
    for (const effect of tr.effects) {
      if (effect.is(openInsert)) menu = opened(tr.state, effect.value, "");
      else if (effect.is(close)) [menu, own] = [null, effect.value ? null : own];
      else if (!menu) continue;
      else if (effect.is(step)) {
        const { length } = menu.list;
        menu = { ...menu, index: (menu.index + effect.value + length) % length };
      } else if (effect.is(search))
        menu = { ...menu, query: effect.value, list: found(effect.value, menu.can), index: 0 };
    }
    if (tr.state.readOnly) menu = null;
    return menu === value.menu && own === value.own ? value : { menu, own };
  },
  empty: none,
  moved: () => none,
  provide: (own) => [
    showTooltip.from(own, ({ menu }) => (menu && seen(menu) ? menu.tip : null)),
    EditorView.contentAttributes.from(own, ({ menu }) => (menu?.spot.at === "slash" && seen(menu) ? points(menu) : {})),
  ],
});
/** The field to search in stays without a match, too. */
const seen = ({ spot, list }: Menu) => spot.at !== "slash" || list.length > 0;
const optionId = ({ id }: Menu, entry: BlockEntry) => `${id}-${entry.id}`;
/** For the element with the focus, which is never the list. */
function points(menu: Menu): Record<string, string> {
  const entry = menu.list[menu.index];
  return { "aria-controls": menu.id, ...(entry && { "aria-activedescendant": optionId(menu, entry) }) };
}

const menuOf = (view: EditorView) => view.state.field(slashField, false)?.menu ?? null;

function leave(view: EditorView, forget = false) {
  if (menuOf(view)) view.dispatch({ effects: close.of(forget) });
}

// A dialog may stay open while an earlier line changes. Never replace a different slash word.
const rememberDatabase = StateEffect.define<Spot>();
const destination = field<{ original: Spot; from: number; to: number } | null>({
  create: () => null,
  update(value, tr) {
    for (const effect of tr.effects)
      if (effect.is(rememberDatabase)) {
        const original = effect.value;
        const { from, to } = original.at === "below" ? original.unit : original;
        return { original, from, to };
      }
    if (!value || !tr.docChanged) return value;
    const from = tr.changes.mapPos(value.from, 1),
      to = tr.changes.mapPos(value.to, -1);
    if (
      from > to ||
      to - from !== value.to - value.from ||
      !tr.startState.doc.slice(value.from, value.to).eq(tr.newDoc.slice(from, to))
    )
      return null;
    return { ...value, from, to };
  },
  empty: null,
  moved: () => null,
});

export function insertDatabase(view: EditorView, original: Spot, id: string) {
  const { state } = view;
  const target = state.field(destination, false);
  if (!target || target.original !== original || state.readOnly || !quiet(view) || !validId(id)) return false;
  const { from, to } = target;
  let spot: Spot;
  if (original.at === "below") {
    const unit = unitAt(state, from);
    if (!unit || unit === "unread" || unit.from !== from || unit.to !== to) return false;
    spot = { at: "below", unit };
  } else {
    if (original.at === "slash" && !begins(state, from)) return false;
    spot = { at: original.at, from, to };
  }
  const entry = blockEntries.find((e) => e.id === "database")!;
  const lines = ["```devbox-db", ...defaultDefinition(id).trimEnd().split("\n"), "```"];
  const placed = place(state, spot, { ...entry, lines });
  if (!placed || !placed.top) return false;
  const start = state.changes(placed.changes).apply(state.doc).lineAt(placed.start).from;
  const change = state.update({
    changes: placed.changes,
    selection: { anchor: start },
    userEvent: "input.block",
    annotations: isolateHistory.of("full"),
    scrollIntoView: true,
  });
  if (!change.docChanged) return false;
  // Radix still owns focus until its close autofocus event. Enter only after it releases the dialog.
  const enter = () =>
    soon(view, () => {
      if (!view.dom.isConnected || view.state.doc !== change.newDoc || !quiet(view)) return;
      const active = document.activeElement;
      if (active && active !== document.body && !view.dom.contains(active)) return;
      if (view.state.selection.main.head === start) enterAt(view, start, true);
    });
  view.dispatch(change);
  return enter;
}

/** Puts in the block that is chosen. While a syllable is open that is ended first. */
function pick(view: EditorView, id: string | undefined) {
  if (!quiet(view)) {
    if (composing(view)) closeSyllable();
    if (!quiet(view)) return void whenQuiet(view, () => later(view, () => pick(view, id)));
  }
  const menu = menuOf(view);
  const entry = menu?.list.find((one) => one.id === id);
  if (!menu || !entry) return;
  if (entry.id === "database") {
    view.state.facet(noteHost)?.newDatabase(menu.spot);
    view.dispatch({ effects: [close.of(true), rememberDatabase.of(menu.spot)] });
    return;
  }
  const placed = place(view.state, menu.spot, entry);
  view.focus();
  if (!placed) {
    leave(view);
    return void refused(view, "differs");
  }
  const table = entry.id === "table" && placed.top ? enterTable(placed.start, { row: 0, column: 0 }) : null;
  view.dispatch({
    changes: placed.changes,
    selection: table?.selection ?? { anchor: placed.cursor },
    effects: [close.of(false), ...[table?.effects ?? []].flat()],
    userEvent: "input.block",
    annotations: isolateHistory.of("full"),
    scrollIntoView: true,
  });
}

/** What a key does with an open list; false when it is not one of the list's. */
function pressed(view: EditorView, key: string): boolean {
  const menu = menuOf(view);
  if (!menu || !seen(menu)) return false;
  if (key === "Escape") {
    leave(view, true);
    view.focus();
  } else if (key === "ArrowDown" || key === "ArrowUp") {
    if (menu.list.length) view.dispatch({ effects: step.of(key === "ArrowDown" ? 1 : -1) });
  } else if (key !== "Enter" && key !== "Tab") return false;
  // The key that has ended a syllable does nothing else.
  else if (!heldSinceComposing(view)) pick(view, menu.list[menu.index]?.id);
  return true;
}

/** Under the end of the block, at the left of its text. */
function under(view: EditorView, spot: Spot) {
  const { state } = view;
  const [from, to] = spot.at === "below" ? [textStart(state, spot.unit.from), spot.unit.to] : [spot.to, spot.to];
  const end = view.coordsAtPos(to, -1);
  const top = view.documentTop + view.lineBlockAt(to).bottom;
  const left = view.coordsAtPos(from, 1)?.left ?? view.coordsAtPos(state.doc.lineAt(to).from, 1)?.left ?? end?.left;
  return { left: left ?? 0, right: left ?? 0, top: end?.top ?? top, bottom: end?.bottom ?? top };
}

function drawList(view: EditorView): TooltipView {
  const dom = document.createElement("div");
  const list = document.createElement("ul");
  const nothing = document.createElement("p");
  dom.className = "cm-note-blocks";
  list.setAttribute("role", "listbox");
  list.setAttribute("aria-label", "넣을 블록");
  nothing.setAttribute("role", "status");
  const first = menuOf(view);
  const off: (() => void)[] = [];
  const input = first && first.spot.at !== "slash" ? searchInput(view, off) : null;
  dom.append(...(input ? [input] : []), list, nothing);

  let drawn: Menu | null = null;
  const draw = () => {
    const menu = menuOf(view);
    if (!menu || menu === drawn) return;
    if (menu.list !== drawn?.list)
      list.replaceChildren(
        ...menu.list.map((entry) => {
          const option = document.createElement("li");
          option.id = optionId(menu, entry);
          option.dataset.block = entry.id;
          option.setAttribute("role", "option");
          option.textContent = entry.name;
          return option;
        }),
      );
    drawn = menu;
    list.id = menu.id;
    list.hidden = !menu.list.length;
    nothing.textContent = menu.list.length ? "" : "맞는 블록이 없습니다";
    for (const [index, option] of [...list.children].entries())
      option.setAttribute("aria-selected", String(index === menu.index));
    if (input) {
      input.removeAttribute("aria-activedescendant");
      for (const [name, value] of Object.entries(points(menu))) input.setAttribute(name, value);
    }
    const chosen = list.children[menu.index] as HTMLElement | undefined;
    if (!chosen) return;
    // Not `scrollIntoView`: that scrolls the note as well.
    const { offsetTop, offsetHeight } = chosen;
    if (offsetTop < list.scrollTop) list.scrollTop = offsetTop;
    else list.scrollTop = Math.max(list.scrollTop, offsetTop + offsetHeight - list.clientHeight);
  };
  draw();
  // The focus stays where it is, and with it an open syllable.
  off.push(
    on(view, list, "mousedown", (event) => event.preventDefault()),
    on<MouseEvent>(view, list, "click", ({ target }) =>
      pick(view, (target as Element).closest<HTMLElement>("li")?.dataset.block),
    ),
  );
  // A press beside the list only closes it: the cursor of the text stays where it was.
  if (input)
    off.push(
      on<MouseEvent>(
        view,
        view.scrollDOM,
        "mousedown",
        (event) => {
          event.preventDefault();
          event.stopPropagation();
          leave(view);
        },
        true,
      ),
    );
  return {
    dom,
    getCoords: input && first ? () => under(view, first.spot) : undefined,
    mount() {
      input?.focus({ preventScroll: true });
      draw();
    },
    update: draw,
    destroy() {
      for (const stop of off) stop();
      if (!input) return;
      // Nothing else has taken the focus of the field that is gone.
      later(view, () => {
        if (document.activeElement === document.body) view.focus();
      });
    },
  };
}

function searchInput(view: EditorView, off: (() => void)[]): HTMLInputElement {
  const input = document.createElement("input");
  input.setAttribute("role", "combobox");
  input.setAttribute("aria-label", "넣을 블록 찾기");
  input.setAttribute("aria-expanded", "true");
  input.setAttribute("aria-autocomplete", "list");
  input.autocomplete = "off";
  input.spellcheck = false;
  off.push(
    on(view, input, "input", () => {
      if (menuOf(view)) view.dispatch({ effects: search.of(input.value) });
    }),
    on<KeyboardEvent>(view, input, "keydown", (event) => {
      // Those that the input method takes are its own.
      if (event.isComposing || event.keyCode === 229) return;
      if (event.shiftKey || event.ctrlKey || event.altKey || event.metaKey || !pressed(view, event.key)) return;
      event.preventDefault();
      event.stopPropagation();
    }),
    on(view, input, "blur", () =>
      later(view, () => {
        // It still has it when the focus went to another window.
        if (document.activeElement !== input && input.isConnected) leave(view);
      }),
    ),
  );
  return input;
}

/** Opens the list with its field for a place in the note, or says why no block can stand there. */
export function openInsertAt(view: EditorView, spot: Spot | Refusal) {
  if (typeof spot === "string") return void refused(view, spot);
  view.dispatch({ effects: [openInsert.of(spot), EditorView.scrollIntoView(posOf(spot))] });
  if (!menuOf(view)) refused(view, whyNone(view.state, spot));
}

/** The place for a new block at `pos`: a blank line itself, or right below the block that is there. */
export function spotAt(state: EditorState, pos: number, wait?: number): Spot | Refusal {
  const { doc } = state;
  if (pos < bodyStart(state)) return "front";
  let line = doc.lineAt(pos);
  if (!line.text.trim()) {
    const units = around(state, line.from, line.from, 0, wait);
    if (units === "unread") return units;
    if (!units.length) return { at: "line", from: line.from, to: line.to };
    // In a list or in code it is a part of what is above it.
    while (line.number > 1 && !line.text.trim()) line = doc.line(line.number - 1);
  }
  const unit = unitAt(state, line.from, wait);
  if (unit === "unread") return unit;
  return unit ? { at: "below", unit } : "differs";
}

/** [+] at the cursor. */
export function openInsertHere(view: EditorView) {
  const { state } = view;
  if (state.readOnly) return;
  const { to, text } = state.doc.lineAt(state.selection.main.head);
  const line: Spot = { at: "line", from: to, to };
  // A blank line in a list is a place of its own, one in code is not.
  const own = to >= bodyStart(state) && !text.trim() && insertable(state, line).size > 0;
  const spot = spotAt(state, to);
  openInsertAt(view, own && typeof spot === "object" && spot.at === "below" ? line : spot);
}

const listKeys = ["ArrowDown", "ArrowUp", "Enter", "Tab", "Escape"];
export const slash: Extension = [
  front,
  summaryMarks,
  destination,
  slashField,
  Prec.highest(keys(listKeys.map((key) => ({ key, run: (view) => pressed(view, key) })))),
  handlers({
    blur(_event, view) {
      later(view, () => {
        if (menuOf(view)?.spot.at === "slash" && !view.hasFocus) leave(view);
      });
      return false;
    },
  }),
];
