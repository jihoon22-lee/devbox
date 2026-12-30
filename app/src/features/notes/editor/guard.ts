/**
 * The safety net of the note editor's extensions. Every function CodeMirror calls is made here: it
 * catches, answers with something harmless and takes the edit view's slot off.
 */
import { invertedEffects } from "@codemirror/commands";
import {
  type ChangeDesc,
  EditorState,
  type Extension,
  Facet,
  type Range,
  RangeSet,
  type RangeValue,
  StateEffect,
  StateField,
  type Transaction,
  type TransactionSpec,
} from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  type DOMEventHandlers,
  EditorView,
  type KeyBinding,
  keymap,
  type PluginValue,
  type TooltipView,
  ViewPlugin,
  type ViewUpdate,
  WidgetType,
} from "@codemirror/view";
import type { MenuItem } from "../../../ui";
import { codeColors } from "../../../ui/code/theme";
import { documentId, layerFailed, layerSlot } from "../../documents/editorLayer";
import type { Spot } from "../blocks/insert";
import type { DatabaseSlot } from "../database/slot";
import type { TextLink } from "./links";

export interface NoteHost {
  database: DatabaseSlot;
  newDatabase(spot: Spot): void;
  source(pos: number): void;
  docId(): string | undefined;
  render(markdown: string, signal?: AbortSignal): Promise<DocumentFragment>;
  copy(text: string): void;
  leave(error: unknown): void;
  follow(link: TextLink): void;
  /** One notice at a time. `toSource`: with a button to the source view, for what can be done there. */
  say(text: string, toSource?: boolean): void;
  /** Opens the menu of a block at a point of the screen. The focus comes back to the editor. */
  menu(at: { x: number; y: number }, items: MenuItem[], label?: string): void;
}

export const noteHost = Facet.define<NoteHost, NoteHost | undefined>({ combine: (values) => values[0] });

/** The note editors on screen that have the net, each with what ends its listeners. */
const mounted = new Map<EditorView, Set<() => void>>();

function targetOf(state: EditorState) {
  return { host: state.facet(noteHost), id: state.facet(documentId) };
}
type Target = ReturnType<typeof targetOf>;

/** A field that failed during creation may itself be needed to compute the facets. */
function leave(state: EditorState | null, error: unknown) {
  leaveLater(() => state && targetOf(state), error);
}

/** CodeMirror reuses the sink across edits. Keep only the target, so the old state can be released. */
function exceptionSink(target: Target) {
  return (error: unknown) => leaveLater(() => target, error);
}

/** Dispatch after the update finishes. A failure without a target affects every note editor. */
function leaveLater(readTarget: () => Target | null, error: unknown) {
  // Never anything of the note: only what was thrown.
  console.error("note editor", error);
  setTimeout(() => {
    const target = readTarget();
    for (const view of [...mounted.keys()]) {
      const host = view.state.facet(noteHost);
      // One view shows many documents, and may show another one by now.
      if (target && (host !== target.host || view.state.facet(documentId) !== target.id)) continue;
      try {
        host?.leave(error);
      } catch (again) {
        console.error("note editor", again);
      }
      view.dispatch({ effects: [layerFailed.of(error), layerSlot.reconfigure(codeColors)], filter: false });
    }
  });
}

/** Runs `run`; a throw leaves the edit view and answers `otherwise`. */
export function safely<T>(state: EditorState | null, run: () => T, otherwise: T): T {
  try {
    return run();
  } catch (error) {
    leave(state, error);
    return otherwise;
  }
}

/** Runs a key command or an event handler. */
function handled(view: EditorView, run: () => boolean | undefined): boolean | undefined {
  const before = view.state.doc;
  try {
    return run();
  } catch (error) {
    leave(view.state, error);
    // What has changed the text has handled the key: nothing else may do its work a second time.
    // What only moved the cursor has not, and the letter or the paste goes on.
    return view.state.doc !== before;
  }
}

/** `empty`: the value when `create` threw. `moved`: the former value carried over the change when `update` threw. */
export function field<T>(spec: {
  create(state: EditorState): T;
  update(value: T, tr: Transaction): T;
  empty: T;
  moved(value: T, changes: ChangeDesc): T;
  provide?(field: StateField<T>): Extension;
}): StateField<T> {
  return StateField.define<T>({
    create: (state) => safely(state, () => spec.create(state), spec.empty),
    update(value, tr) {
      // `startState`, not `state`: the new state is what is being computed here.
      try {
        return spec.update(value, tr);
      } catch (error) {
        leave(tr.startState, error);
        // The former value as it is would point outside the text and throw again while drawing.
        return safely(tr.startState, () => spec.moved(value, tr.changes), spec.empty);
      }
    },
    provide: spec.provide,
  });
}

/** Effects stored in history must survive both grouping and edits outside history. */
export function reversible<T>(reverse: (value: T, tr: Transaction) => T, map: (value: T, by: ChangeDesc) => T) {
  const effect = StateEffect.define<T>({ map: (value, by) => safely(null, () => map(value, by), undefined) });
  const history = invertedEffects.of((tr) =>
    safely(tr.startState, () => {
      if (!tr.docChanged) return [];
      const found = tr.effects.filter((e) => e.is(effect));
      return found.reverse().map((e) => effect.of(reverse(e.value, tr)));
    }, []),
  );
  return { effect, history };
}

/** Decorations read from a field, block ones among them. In place of `provide`'s own `decorations.from`. */
export function drawn<T>(field: StateField<T>, read: (value: T) => DecorationSet): Extension {
  return EditorView.decorations.compute([field], (state) =>
    safely(state, () => read(state.field(field)), Decoration.none),
  );
}

/** Only points that stay empty across edits and have no height or line break hints. */
export function inlinePoint({ from, to, value }: Range<Decoration>): boolean {
  if (!value.point || from !== to || value.spec.block || value.startSide !== value.endSide) return false;
  const widget: WidgetType | undefined = value.spec.widget;
  return !widget || (widget.estimatedHeight === -1 && widget.lineBreaks === 0);
}

/** Supply the same immutable points after height comparison. CodeMirror handles folds and offscreen selections. */
export function drawnInline<T>(field: StateField<T>, read: (value: T) => DecorationSet): Extension {
  return EditorView.decorations.of((view) => safely(view.state, () => read(view.state.field(field)), Decoration.none));
}

/** CodeMirror refuses these from a plugin, in the middle of drawing. */
function allowed(view: EditorView, set: DecorationSet): DecorationSet {
  const refused = (from: number, to: number, value: Decoration) =>
    value.point && (!!value.spec.block || to > view.state.doc.lineAt(from).to);
  for (const cursor = set.iter(); cursor.value; cursor.next()) {
    if (!refused(cursor.from, cursor.to, cursor.value)) continue;
    leave(view.state, new RangeError("A plugin may not give block decorations or replace line breaks"));
    return set.update({ filter: (from, to, value) => !refused(from, to, value) });
  }
  return set;
}

function guarded<This>(map: DOMEventHandlers<This>): DOMEventHandlers<This> {
  type Handler = (this: This, event: Event, view: EditorView) => boolean | undefined;
  return Object.fromEntries(
    Object.entries(map as Record<string, Handler>).map(([type, run]) => [
      type,
      function (this: This, event: Event, view: EditorView) {
        return handled(view, () => run.call(this, event, view));
      },
    ]),
  ) as DOMEventHandlers<This>;
}

/** CodeMirror itself catches what `create`, `update` and `destroy` throw and tells `exceptionSink`. */
export function plugin<V extends PluginValue>(
  create: (view: EditorView) => V,
  spec?: { decorations?(value: V): DecorationSet; eventHandlers?: DOMEventHandlers<V> },
): ViewPlugin<V> {
  const decorations = spec?.decorations;
  return ViewPlugin.define<V>(create, {
    eventHandlers: spec?.eventHandlers && guarded(spec.eventHandlers),
    provide: decorations
      ? (own) =>
          EditorView.decorations.of((view) => {
            const value = view.plugin(own);
            if (!value) return Decoration.none;
            return safely(view.state, () => allowed(view, decorations(value)), Decoration.none);
          })
      : undefined,
  });
}

export function atoms(read: (view: EditorView) => RangeSet<RangeValue>): Extension {
  return EditorView.atomicRanges.of((view) => safely(view.state, () => read(view), RangeSet.empty));
}

export function handlers(map: DOMEventHandlers<unknown>): Extension {
  return EditorView.domEventHandlers(guarded(map));
}

export function listener(run: (update: ViewUpdate) => void): Extension {
  return EditorView.updateListener.of((update) => safely(update.state, () => run(update), undefined));
}

export function filter(run: (tr: Transaction) => TransactionSpec | readonly TransactionSpec[]): Extension {
  return EditorState.transactionFilter.of((tr) =>
    safely(
      tr.startState,
      () => {
        const answer = run(tr);
        // Resolved here: CodeMirror would do it after the net, and a wrong answer would refuse all typing.
        return answer === tr ? tr : tr.startState.update(...[answer].flat(), { filter: false });
      },
      tr,
    ),
  );
}

export function keys(bindings: readonly KeyBinding[]): Extension {
  return keymap.of(
    bindings.map((binding) => {
      const { run, shift, any } = binding;
      return {
        ...binding,
        run: run && ((view: EditorView) => !!handled(view, () => run(view))),
        shift: shift && ((view: EditorView) => !!handled(view, () => shift(view))),
        any: any && ((view: EditorView, event: KeyboardEvent) => !!handled(view, () => any(view, event))),
      };
    }),
  );
}

/**
 * Listens on an element of a widget or tooltip, or on the document or window while a button is held.
 * The listener ends on cleanup or when the edit view ends. Pass true to listen during capture.
 */
export function on<E extends Event>(
  view: EditorView,
  target: HTMLElement | Document | Window,
  type: string,
  run: (event: E) => void,
  options: boolean | AddEventListenerOptions = false,
): () => void {
  const listen = (event: Event) => safely(view.state, () => run(event as E), undefined);
  const off = () => {
    target.removeEventListener(type, listen, options);
    mounted.get(view)?.delete(off);
  };
  target.addEventListener(type, listen, options);
  mounted.get(view)?.add(off);
  return off;
}

/** The native menu comes with the press or, on Windows, just after release. */
const pendingMenu = new WeakMap<EditorView, () => void>();
export function suppressMenu(view: EditorView, key: string) {
  pendingMenu.get(view)?.();
  const clear = () => {
    for (const off of ends.splice(0)) off();
    if (pendingMenu.get(view) === clear) pendingMenu.delete(view);
  };
  const ends = [
    on<MouseEvent>(view, document, "contextmenu", (event) => {
      if (event.button !== 2) event.preventDefault();
    }),
    on<KeyboardEvent>(view, document, "keyup", (event) => {
      if (event.key === key) later(view, clear);
    }),
    on(view, window, "blur", clear),
  ];
  pendingMenu.set(view, clear);
}

/** Runs `run` right behind the update that goes on now, before anything is drawn or another key comes. */
export function soon(view: EditorView, run: () => void): void {
  queueMicrotask(() => safely(view.state, run, undefined));
}

/** Runs `run` once what goes on now is over, or in `wait` ms. */
export function later(view: EditorView, run: () => void, wait = 0): void {
  setTimeout(() => safely(view.state, run, undefined), wait);
}

/**
 * Calls `run` once when the button that is down now is up again: with the release, with the end of the drag it
 * became, or with the first move without a button when neither came.
 */
export function whenReleased(view: EditorView, run: (event: MouseEvent) => void): void {
  const over = (event: MouseEvent) => {
    for (const off of ends) off();
    run(event);
  };
  const ends = [
    on<MouseEvent>(view, window, "mouseup", over),
    on<MouseEvent>(view, window, "dragend", over),
    on<MouseEvent>(view, window, "mousemove", (event) => {
      if (!event.buttons) over(event);
    }),
  ];
}

/** A tooltip's `create`. CodeMirror tells tooltips apart by this function, so make one for each target once. */
export function bubble(draw: (view: EditorView) => TooltipView): (view: EditorView) => TooltipView {
  return (view) => {
    let tip: TooltipView;
    try {
      tip = draw(view);
    } catch (error) {
      leave(view.state, error);
      return { dom: document.createElement("div") };
    }
    const { getCoords, mount, update, positioned, destroy } = tip;
    const call = (run: () => void) => safely(view.state, run, undefined);
    return {
      dom: tip.dom,
      offset: tip.offset,
      overlap: tip.overlap,
      resize: tip.resize,
      getCoords:
        getCoords &&
        ((pos) => safely(view.state, () => getCoords.call(tip, pos), { left: 0, right: 0, top: 0, bottom: 0 })),
      mount: mount && ((host) => call(() => mount.call(tip, host))),
      update: update && ((change) => call(() => update.call(tip, change))),
      positioned: positioned && ((space) => call(() => positioned.call(tip, space))),
      destroy: destroy && (() => call(() => destroy.call(tip))),
    };
  };
}

export abstract class SafeWidget extends WidgetType {
  /** True for a widget a block decoration shows: `toDOM` is not told. */
  readonly block: boolean = false;
  abstract draw(view: EditorView): HTMLElement;
  redraw?(dom: HTMLElement, view: EditorView): boolean;
  abstract same(other: this): boolean;
  owns?(event: Event): boolean;
  gone?(dom: HTMLElement): void;

  toDOM(view: EditorView): HTMLElement {
    try {
      return this.draw(view);
    } catch (error) {
      leave(view.state, error);
      const failed = document.createElement(this.block ? "pre" : "span");
      failed.textContent = "이 블록을 그리지 못했습니다.";
      return failed;
    }
  }
  override updateDOM(dom: HTMLElement, view: EditorView): boolean {
    return safely(view.state, () => this.redraw?.(dom, view) ?? false, false);
  }
  // The three below are not told which editor asks, so a throw there leaves every one.
  override eq(other: WidgetType): boolean {
    return safely(null, () => this.same(other as this), false);
  }
  override ignoreEvent(event: Event): boolean {
    return safely(null, () => this.owns?.(event) ?? true, true);
  }
  override destroy(dom: HTMLElement): void {
    safely(null, () => this.gone?.(dom), undefined);
  }
}

export const guard: Extension = [
  EditorView.exceptionSink.compute([noteHost, documentId], (state) => exceptionSink(targetOf(state))),
  ViewPlugin.define((view) => {
    const ends = new Set<() => void>();
    mounted.set(view, ends);
    return {
      destroy() {
        for (const off of [...ends]) off();
        mounted.delete(view);
      },
    };
  }),
];
