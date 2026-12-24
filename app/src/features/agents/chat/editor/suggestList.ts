import {
  acceptCompletion,
  autocompletion,
  type Completion,
  type CompletionContext,
  type CompletionResult,
  closeCompletion,
  completionStatus,
  moveCompletionSelection,
  pickedCompletion,
  startCompletion,
} from "@codemirror/autocomplete";
import { isolateHistory } from "@codemirror/commands";
import { EditorState, type Extension, Facet, StateEffect, StateField } from "@codemirror/state";
import { type Command, EditorView, keymap, showTooltip, tooltips } from "@codemirror/view";
import type { Found, Suggestion, SuggestNow, SuggestSource } from "../suggest";
import { setMark } from "./commandMark";

/** What is asked for candidates. The first one that has a part at the cursor is the only one. */
export const suggestSources = Facet.define<readonly SuggestSource[], readonly SuggestSource[]>({
  combine: (lists) => lists[0] ?? [],
});

/** The word at the cursor, as places in the text. */
interface Place {
  source: SuggestSource;
  from: number;
  to: number;
  query: string;
}
function placeIn(state: EditorState): Place | undefined {
  const { head, empty } = state.selection.main;
  if (!empty) return undefined;
  const { from, number, text } = state.doc.lineAt(head);
  const line = { before: text.slice(0, head - from), after: text.slice(head - from), first: number === 1 };
  for (const source of state.facet(suggestSources)) {
    const at = source.at(line);
    if (at) return { source, from: from + at.from, to: from + at.to, query: at.query };
  }
  return undefined;
}

const leaving = StateEffect.define<null>();
/**
 * Whether something is looked for at the cursor. Only typing starts it: a list that opened over a pasted
 * `/…` or a text from outside would take the next Enter.
 */
const looking = StateField.define<boolean>({
  create: () => false,
  update(on, tr) {
    if (tr.effects.some((effect) => effect.is(leaving))) return false;
    if (tr.isUserEvent("input.type")) return !!placeIn(tr.state);
    if (!on || (!tr.docChanged && !tr.selection)) return on;
    const now = placeIn(tr.state);
    if (tr.docChanged) return !!now && tr.isUserEvent("delete");
    const before = placeIn(tr.startState);
    return !!now && now.source.id === before?.source.id && now.from === before.from;
  },
});

/** Also while it is dimmed because the next letter is looked for: a pick does nothing then, and the key is spent. */
export const listShown = (state: EditorState): boolean => state.facet(showTooltip).some(Boolean);

/**
 * Since when a list is there that was told anew while the user looked at another one, `Infinity` until it is
 * drawn. CodeMirror counts the time in which a list takes no key only from when it opened.
 */
const renewed = StateField.define<number>({
  create: () => 0,
  update(since, tr) {
    const told = tr.startState.facet(suggestSources) !== tr.state.facet(suggestSources);
    if (told && listShown(tr.startState)) return Number.POSITIVE_INFINITY;
    return since === Number.POSITIVE_INFINITY && completionStatus(tr.state) === "active" ? Date.now() : since;
  },
});
/** As `interactionDelay`. */
const tooEarly = (state: EditorState) => Date.now() - state.field(renewed) < 75;

export const pickSuggestion: Command = (view) => !tooEarly(view.state) && acceptCompletion(view);
/** Until the next letter that is typed. */
export const closeList: Command = closeCompletion;
/** Nothing is looked for any more. */
export function leaveSuggestions(view: EditorView): void {
  if (view.state.field(looking)) view.dispatch({ effects: leaving.of(null) });
}

function completionOf({ label, detail, insert, command }: Suggestion): Completion {
  return {
    label,
    detail,
    apply(view, picked, from, to) {
      // A space that is there already is the one that comes along.
      const spaced = insert.endsWith(" ") && /[^\S\n]/.test(view.state.sliceDoc(to, to + 1));
      view.dispatch({
        changes: { from, to, insert: spaced ? insert.slice(0, -1) : insert },
        selection: { anchor: from + insert.length },
        effects: command === undefined ? [] : setMark.of({ name: command, origin: "typed" }),
        // A step of its own to undo.
        annotations: [pickedCompletion.of(picked), isolateHistory.of("full")],
        userEvent: "input.complete",
        scrollIntoView: true,
      });
    },
  };
}

/**
 * What is found, as CodeMirror takes it. It knows the chosen candidate by its object, so one that is found
 * again stays the same object, also when the list was told anew.
 */
function results() {
  let last = { typed: "", options: new Map<string, Completion>() };
  return (place: Place, typed: string, found?: Found): CompletionResult => {
    const items = found?.items ?? [];
    // What was chosen before gives way to the one that has just been written in full.
    const full = typed !== last.typed && items[0]?.insert.trim().toLowerCase() === typed.toLowerCase();
    const options = new Map<string, Completion>();
    for (const item of items) {
      const key = JSON.stringify([item.label, item.detail, item.insert, item.command]);
      options.set(key, (!full && last.options.get(key)) || completionOf(item));
    }
    last = { typed, options };
    // Also without options: after `null` CodeMirror would not ask again for what was typed in the meantime.
    return { from: place.from, to: place.to, options: [...options.values()], filter: false };
  };
}

const move = (forward: boolean, by?: "page"): Command => {
  const run = moveCompletionSelection(forward, by);
  // The cursor stays where it is also when it is too early for a move.
  return (view) => (!tooEarly(view.state) && run(view)) || listShown(view.state);
};

const SELECTED = ".cm-tooltip.cm-tooltip-autocomplete > ul > li[aria-selected]";
const look = EditorView.theme({
  ".cm-tooltip.cm-tooltip-autocomplete": {
    // As wide as what is in it wherever the word is, but not wider than the box.
    width: "max-content",
    maxWidth: "100%",
    border: "1px solid var(--border-strong)",
    borderRadius: "var(--radius-md)",
    backgroundColor: "var(--surface)",
    color: "var(--fg)",
    boxShadow: "var(--shadow-2)",
    overflow: "hidden",
    pointerEvents: "auto",
    zIndex: "var(--z-popover)",
  },
  ".cm-tooltip.cm-tooltip-autocomplete > ul": {
    minWidth: "min(250px, 100%)",
    maxWidth: "100%",
    maxHeight: "240px",
    fontFamily: "inherit",
    fontSize: "var(--text-sm)",
  },
  ".cm-tooltip.cm-tooltip-autocomplete > ul > li": {
    display: "flex",
    gap: "var(--space-2)",
    padding: "2px var(--space-2)",
    lineHeight: "20px",
  },
  [SELECTED]: { backgroundColor: "var(--selection)", color: "var(--fg)" },
  ".cm-tooltip-autocomplete-disabled": { opacity: "0.6" },
  ".cm-completionLabel, .cm-tooltip .cm-completionDetail": { overflow: "hidden", textOverflow: "ellipsis" },
  ".cm-completionLabel": { flex: "none", maxWidth: "60%" },
  ".cm-tooltip .cm-completionDetail": { margin: "0", color: "var(--fg-muted)", fontStyle: "normal" },
});

/**
 * The list of candidates over the line that is written, put into `parent`, which is as wide as the editor.
 * `tell` hears of each search, and of its end when the cursor leaves the word.
 */
export function suggestList(parent: HTMLElement, tell: (now: SuggestNow | undefined) => void): Extension {
  let now: SuggestNow | undefined;
  const say = (next: SuggestNow | undefined) => {
    if (next === now) return;
    now = next;
    tell(next);
  };
  const resultOf = results();
  const search = ({ state, view }: CompletionContext): CompletionResult | Promise<CompletionResult> | null => {
    const place = state.field(looking) ? placeIn(state) : undefined;
    if (!place) return null;
    const { source, query } = place;
    const typed = state.sliceDoc(place.from, state.selection.main.head);
    const found = source.find(query);
    if (!(found instanceof Promise)) {
      say({ source: source.id, query, found });
      return resultOf(place, typed, found);
    }
    const asked = { source: source.id, query };
    say(asked);
    return found.then((found) => {
      const here = view && placeIn(view.state);
      // Otherwise the next search is on its way, or none is wanted.
      if (found && now === asked && here?.source === source && here.query === query) say({ ...asked, found });
      return resultOf(place, typed, found);
    });
  };
  return [
    looking,
    renewed,
    look,
    EditorState.phrases.of({ Completions: "후보" }),
    // The default place, `fixed`, is off by the zoom of the page.
    tooltips({
      parent,
      position: "absolute",
      tooltipSpace: () =>
        (parent.closest("[data-chat]") ?? parent.ownerDocument.documentElement).getBoundingClientRect(),
    }),
    autocompletion({
      override: [search],
      defaultKeymap: false,
      icons: false,
      aboveCursor: true,
      // The default of 100 ms is the whole time there is until the list is drawn.
      activateOnTypingDelay: 0,
      maxRenderedOptions: 100,
    }),
    keymap.of([
      { key: "ArrowDown", run: move(true) },
      { key: "ArrowUp", run: move(false) },
      { key: "PageDown", run: move(true, "page") },
      { key: "PageUp", run: move(false, "page") },
    ]),
    EditorView.updateListener.of(({ view, state, startState, transactions }) => {
      if (!state.field(looking)) {
        if (startState.field(looking)) closeCompletion(view);
        return say(undefined);
      }
      // CodeMirror stops at a search that found nothing, and at some deletions: it goes on only with the next
      // typed letter. A list the user closed stays closed until then.
      const none = now?.found?.items.length === 0;
      const stopped = completionStatus(state) === null;
      const deleted = transactions.some((tr) => tr.isUserEvent("delete"));
      const told = startState.facet(suggestSources) !== state.facet(suggestSources);
      if ((deleted && stopped && (none || listShown(startState))) || (told && (none || !stopped)))
        startCompletion(view);
    }),
  ];
}
