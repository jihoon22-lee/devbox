import { defaultKeymap } from "@codemirror/commands";
import { Compartment, EditorState, type Extension, RangeSet, StateField } from "@codemirror/state";
import { Decoration, EditorView, keymap, runScopeHandlers, showTooltip, WidgetType } from "@codemirror/view";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test, vi } from "vitest";
import { codeColors } from "../../../ui/code/theme";
import { documentId, layerFailed, layerSlot } from "../../documents/editorLayer";
import { createSlot } from "../database/slot";
import {
  atoms,
  bubble,
  drawn,
  field,
  filter,
  guard,
  handlers,
  keys,
  later,
  listener,
  noteHost,
  on,
  plugin,
  SafeWidget,
} from "./guard";

const rangeGeometry = ["getClientRects", "getBoundingClientRect"] as const;
const originalGeometry = rangeGeometry.map((name) => Object.getOwnPropertyDescriptor(Range.prototype, name));
beforeAll(() => {
  Object.defineProperties(Range.prototype, {
    getClientRects: { configurable: true, value: () => [] },
    getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
  });
});
afterAll(() => {
  rangeGeometry.forEach((name, index) => {
    const original = originalGeometry[index];
    if (original) Object.defineProperty(Range.prototype, name, original);
    else Reflect.deleteProperty(Range.prototype, name);
  });
});

const views: EditorView[] = [];
const leave = vi.fn();
let errors: ReturnType<typeof vi.spyOn>;
beforeEach(() => {
  vi.useFakeTimers();
  leave.mockReset();
  errors = vi.spyOn(console, "error").mockImplementation(() => {});
});
afterEach(() => {
  for (const view of views.splice(0)) view.destroy();
  vi.runAllTimers();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

function mount(extension: Extension, doc = "one\ntwo", id = "doc-1") {
  const told: unknown[] = [];
  const host = {
    database: createSlot(),
    newDatabase() {},
    source() {},
    render: async () => document.createDocumentFragment(),
    copy() {},
    docId: () => id,
    leave,
    follow() {},
    say() {},
    menu() {},
  };
  const view = new EditorView({
    parent: document.body,
    state: EditorState.create({ doc, extensions: [noteHost.of(host), layerSlot.of([guard, extension, codeColors])] }),
    dispatchTransactions(transactions, editor) {
      editor.update(transactions);
      for (const tr of transactions) for (const effect of tr.effects) if (effect.is(layerFailed)) told.push(effect);
    },
  });
  views.push(view);
  return { view, told };
}
/** The slot is emptied later, once, and the host hears of it. */
function left({ view, told }: ReturnType<typeof mount>) {
  vi.runAllTimers();
  expect(layerSlot.get(view.state)).toBe(codeColors);
  expect(leave).toHaveBeenCalledTimes(1);
  expect(told).toHaveLength(1);
  expect(errors).toHaveBeenCalledWith("note editor", expect.any(Error));
}
const fail = (): never => {
  throw new Error("boom");
};
const type = (view: EditorView, insert = "x") => view.dispatch({ changes: { from: 0, insert } });
const end = (view: EditorView) =>
  view.dispatch({ changes: { from: view.state.doc.length - 3, to: view.state.doc.length } });

describe("field", () => {
  test("answers `empty` when create throws", () => {
    const made = field<number>({ create: fail, update: (value) => value, empty: -1, moved: (value) => value });
    const editor = mount(made);
    expect(editor.view.state.field(made)).toBe(-1);
    left(editor);
  });

  test("can fail while the document id still depends on the field being created", () => {
    const made = field<number>({ create: fail, update: (value) => value, empty: -1, moved: (value) => value });
    const editor = mount([made, documentId.from(made, () => "doc-1")]);
    expect(editor.view.state.field(made)).toBe(-1);
    left(editor);
  });

  const marks = (moved: "moves" | "throws") =>
    field({
      create: () => Decoration.set(Decoration.mark({ class: "m" }).range(4, 7)),
      update: fail,
      empty: Decoration.none,
      moved: moved === "moves" ? (value, changes) => value.map(changes) : fail,
      provide: (own) => EditorView.decorations.from(own),
    });

  test("carries the former value over the change when update throws", () => {
    const made = marks("moves");
    const editor = mount(made);
    type(editor.view);
    expect(editor.view.state.field(made).iter().from).toBe(5);
    // The decorations followed the text, so deleting the end does not throw again while drawing.
    expect(() => end(editor.view)).not.toThrow();
    expect(editor.view.state.doc.toString()).toBe("xone\n");
    left(editor);
  });

  test("answers `empty` when `moved` throws too", () => {
    const made = marks("throws");
    const editor = mount(made);
    type(editor.view);
    expect(editor.view.state.field(made)).toBe(Decoration.none);
    left(editor);
  });
});

describe("drawn", () => {
  test("answers no decorations when reading them from the field throws", () => {
    const made = field<number>({
      create: () => 0,
      update: (value) => value + 1,
      empty: 0,
      moved: (value) => value,
      provide: (own) => drawn(own, (value) => (value ? fail() : Decoration.none)),
    });
    const editor = mount(made);
    expect(() => type(editor.view)).not.toThrow();
    expect(editor.view.state.doc.toString()).toBe("xone\ntwo");
    left(editor);
  });
});

describe("exception sink", () => {
  test("leaves the same document after an edit without reading the previous state", () => {
    const editor = mount(documentId.of("doc-1"));
    const previous = editor.view.state;
    const [sink] = previous.facet(EditorView.exceptionSink);
    type(editor.view);
    const read = vi.spyOn(previous, "facet");
    sink?.(new Error("boom"));
    expect(leave).not.toHaveBeenCalled();
    left(editor);
    expect(read).not.toHaveBeenCalled();
  });

  test("ignores a pending error and handles new errors after the same host switches documents", () => {
    const slot = new Compartment();
    const editor = mount(slot.of(documentId.of("doc-1")));
    const { view } = editor;
    const [sink] = view.state.facet(EditorView.exceptionSink);
    sink?.(new Error("before"));
    view.dispatch({ effects: slot.reconfigure(documentId.of("doc-2")) });
    vi.runAllTimers();
    expect(leave).not.toHaveBeenCalled();
    expect(editor.told).toHaveLength(0);
    const error = new Error("after");
    view.state.facet(EditorView.exceptionSink)[0]?.(error);
    left(editor);
    expect(leave).toHaveBeenCalledWith(error);
  });
});

describe("plugin", () => {
  test.each([
    ["create", () => plugin(fail)],
    ["update", () => plugin(() => ({ update: fail }))],
  ])("leaves when %s throws", (_, make) => {
    const editor = mount(make());
    type(editor.view);
    left(editor);
  });

  test("leaves when destroy throws", () => {
    const made = plugin(() => ({ destroy: fail }));
    const slot = [made];
    const editor = mount(slot);
    editor.view.dispatch({ effects: layerSlot.reconfigure([guard, codeColors]) });
    vi.runAllTimers();
    expect(leave).toHaveBeenCalledTimes(1);
    expect(layerSlot.get(editor.view.state)).toBe(codeColors);
  });

  test("answers no decorations when they throw", () => {
    const editor = mount(plugin(() => ({}), { decorations: fail }));
    expect(editor.view.contentDOM.textContent).toBe("onetwo");
    left(editor);
  });

  class Text extends WidgetType {
    toDOM() {
      const dom = document.createElement("b");
      dom.textContent = "W";
      return dom;
    }
  }

  test.each([
    ["a block widget", Decoration.widget({ widget: new Text(), block: true }).range(0)],
    ["a replacement of a line break", Decoration.replace({ widget: new Text() }).range(1, 6)],
  ])("drops only %s", (_, refused) => {
    const kept = Decoration.mark({ class: "kept" }).range(4, 7);
    const set = Decoration.set([refused, kept], true);
    const editor = mount(plugin(() => ({}), { decorations: () => set }));
    expect(editor.view.contentDOM.textContent).toBe("onetwo");
    expect(editor.view.contentDOM.querySelector(".kept")?.textContent).toBe("two");
    left(editor);
  });

  test("answers false when an event handler throws", () => {
    const editor = mount(plugin(() => ({}), { eventHandlers: { mousedown: fail } }));
    const event = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
    editor.view.contentDOM.dispatchEvent(event);
    left(editor);
  });
});

test("atoms answers an empty set", () => {
  const editor = mount(atoms(fail));
  for (const read of editor.view.state.facet(EditorView.atomicRanges)) expect(read(editor.view)).toBe(RangeSet.empty);
  left(editor);
});

test("handlers and keys have handled nothing when they throw", () => {
  const editor = mount([handlers({ keydown: fail }), keys([{ key: "a", run: fail }])]);
  expect(runScopeHandlers(editor.view, new KeyboardEvent("keydown", { key: "a" }), "editor")).toBe(false);
  const event = new KeyboardEvent("keydown", { key: "b", bubbles: true, cancelable: true });
  editor.view.contentDOM.dispatchEvent(event);
  expect(event.defaultPrevented).toBe(false);
  left(editor);
});

// A key or an event must never do its work twice: what has changed the text has been handled.
test("a key that threw after changing the text is not run by the next binding", () => {
  const enter = keys([
    {
      key: "Enter",
      run: (view) => {
        view.dispatch(view.state.replaceSelection("\n"));
        return fail();
      },
    },
  ]);
  const editor = mount([enter, keymap.of(defaultKeymap)]);
  const event = new KeyboardEvent("keydown", { key: "Enter", keyCode: 13, bubbles: true, cancelable: true });
  editor.view.contentDOM.dispatchEvent(event);
  expect(editor.view.state.doc.toString()).toBe("\none\ntwo");
  expect(event.defaultPrevented).toBe(true);
  left(editor);
});

test.each([
  ["handlers", (run: (view: EditorView) => boolean) => handlers({ dblclick: (_, view) => run(view) })],
  [
    "a plugin's handlers",
    (run: (view: EditorView) => boolean) => plugin(() => ({}), { eventHandlers: { dblclick: (_, view) => run(view) } }),
  ],
])("%s have handled an event they changed the text for", (_, make) => {
  const editor = mount(
    make((view) => {
      type(view);
      return fail();
    }),
  );
  const event = new MouseEvent("dblclick", { bubbles: true, cancelable: true });
  editor.view.contentDOM.dispatchEvent(event);
  expect(event.defaultPrevented).toBe(true);
  left(editor);
});

// Nothing of the work itself is done: a letter or a paste must not be swallowed.
describe("what only moved the cursor before it threw has handled nothing", () => {
  const prepare = (view: EditorView) => {
    view.dispatch({ selection: { anchor: view.state.doc.length } });
    return fail();
  };

  test("a key", () => {
    const editor = mount([keys([{ key: "Enter", run: prepare }]), keymap.of(defaultKeymap)]);
    const event = new KeyboardEvent("keydown", { key: "Enter", keyCode: 13, bubbles: true, cancelable: true });
    editor.view.contentDOM.dispatchEvent(event);
    expect(editor.view.state.doc.toString()).toBe("one\ntwo\n");
    left(editor);
  });

  test("a paste", () => {
    const editor = mount(handlers({ paste: (_, view) => prepare(view) }));
    const event = new Event("paste", { bubbles: true, cancelable: true });
    Object.assign(event, { clipboardData: { getData: (type: string) => (type === "text/plain" ? "!" : "") } });
    editor.view.contentDOM.dispatchEvent(event);
    expect(editor.view.state.doc.toString()).toBe("one\ntwo!");
    left(editor);
  });
});

test("listener keeps the change", () => {
  const editor = mount(listener(fail));
  type(editor.view);
  expect(editor.view.state.doc.toString()).toBe("xone\ntwo");
  left(editor);
});

test("filter lets the change through as it came", () => {
  const editor = mount(filter(fail));
  type(editor.view);
  expect(editor.view.state.doc.toString()).toBe("xone\ntwo");
  left(editor);
});

test.each([
  ["a selection past the end", { selection: { anchor: 999 } }],
  ["a change past the end", { changes: { from: 999, insert: "y" } }],
])("a filter that answers %s lets the change through as it came", (_, wrong) => {
  const editor = mount(filter((tr) => [tr, wrong]));
  expect(() => type(editor.view)).not.toThrow();
  type(editor.view, "y");
  expect(editor.view.state.doc.toString()).toBe("yxone\ntwo");
  left(editor);
});

test("a filter's answer is still applied", () => {
  const editor = mount(filter((tr) => (tr.docChanged ? [tr, { changes: { from: 0, insert: "-" } }] : tr)));
  type(editor.view);
  expect(editor.view.state.doc.toString()).toBe("x-one\ntwo");
  expect(leave).not.toHaveBeenCalled();
});

describe("on", () => {
  test("leaves when the listener throws", () => {
    const editor = mount([]);
    on(editor.view, document, "pointerup", fail);
    document.dispatchEvent(new Event("pointerup"));
    left(editor);
  });

  test.each([
    ["is ended", (_: EditorView, off: () => void) => off()],
    ["outlives its editor", (view: EditorView) => view.destroy()],
    ["outlives the edit view", (view: EditorView) => view.dispatch({ effects: layerSlot.reconfigure(codeColors) })],
  ])("hears nothing once it %s", (_, stop) => {
    const { view } = mount([]);
    const run = vi.fn();
    const offs = [on(view, document, "pointerup", run), on(view, window, "pointermove", run)];
    stop(view, () => {
      for (const off of offs) off();
    });
    document.dispatchEvent(new Event("pointerup"));
    window.dispatchEvent(new Event("pointermove"));
    expect(run).not.toHaveBeenCalled();
  });
});

test("what runs later leaves when it throws", () => {
  const mounted = mount([]);
  const run = vi.fn(fail);
  later(mounted.view, run);
  expect(run).not.toHaveBeenCalled();
  left(mounted);
});

describe("bubble", () => {
  const tip = (create: ReturnType<typeof bubble>) => showTooltip.of({ pos: 0, create });

  test("is an empty element when it cannot be made", () => {
    const create = bubble(fail);
    const editor = mount(tip(create));
    expect(create(editor.view).dom.childNodes).toHaveLength(0);
    left(editor);
  });

  test.each(["mount", "update", "destroy", "positioned"] as const)("leaves when %s throws", (name) => {
    const editor = mount([]);
    const made = bubble(() => ({ dom: document.createElement("div"), [name]: fail }))(editor.view);
    expect(() => made[name]?.(undefined as never)).not.toThrow();
    left(editor);
  });
});

describe("SafeWidget", () => {
  class Broken extends SafeWidget {
    constructor(
      private readonly at: "draw" | "redraw" | "same" | "owns" | "gone",
      override readonly block = false,
    ) {
      super();
    }
    draw() {
      if (this.at === "draw") fail();
      return document.createElement("i");
    }
    override redraw() {
      return this.at === "redraw" ? fail() : true;
    }
    same() {
      return this.at === "same" ? fail() : true;
    }
    override owns() {
      return this.at === "owns" ? fail() : false;
    }
    override gone() {
      if (this.at === "gone") fail();
    }
  }

  test.each([
    ["a span in a line", false, "SPAN"],
    ["a pre for a block", true, "PRE"],
  ])("says it could not draw, as %s", (_, block, tag) => {
    const made = StateField.define({
      create: () => Decoration.set(Decoration.widget({ widget: new Broken("draw", block), block }).range(0)),
      update: (value) => value,
      provide: (own) => EditorView.decorations.from(own),
    });
    const editor = mount(made);
    const failed = editor.view.contentDOM.querySelector(tag);
    expect(failed?.textContent).toBe("이 블록을 그리지 못했습니다.");
    left(editor);
  });

  test("answers for a redraw that throws", () => {
    const editor = mount([]);
    expect(new Broken("redraw").updateDOM(document.createElement("i"), editor.view)).toBe(false);
    left(editor);
  });

  // These are not told their editor, so every note editor leaves.
  test.each([
    ["same", (widget: Broken) => expect(widget.eq(widget)).toBe(false)],
    ["owns", (widget: Broken) => expect(widget.ignoreEvent(new Event("x"))).toBe(true)],
    ["gone", (widget: Broken) => widget.destroy(document.createElement("i"))],
  ] as const)("takes every note editor off when %s throws", (at, call) => {
    const first = mount([]);
    const second = mount([], "other", "doc-2");
    call(new Broken(at));
    vi.runAllTimers();
    expect(leave).toHaveBeenCalledTimes(2);
    for (const { view } of [first, second]) expect(layerSlot.get(view.state)).toBe(codeColors);
  });
});

test("leaves the document whose state failed, not the one the screen shows by then", () => {
  const run = vi.fn(fail);
  const state = (id: string) =>
    EditorState.create({
      extensions: [
        documentId.of(id),
        // What a screen answers: the note it is on.
        noteHost.of({
          database: createSlot(),
          newDatabase() {},
          source() {},
          render: async () => document.createDocumentFragment(),
          copy() {},
          docId: () => "doc-b",
          leave,
          follow() {},
          say() {},
          menu() {},
        }),
        layerSlot.of([guard, listener(run), codeColors]),
      ],
    });
  const view = new EditorView({ parent: document.body, state: state("doc-a") });
  views.push(view);
  view.dispatch({ changes: { from: 0, insert: "x" } });
  view.setState(state("doc-b"));
  vi.runAllTimers();
  expect(leave).not.toHaveBeenCalled();
  expect(layerSlot.get(view.state)).not.toBe(codeColors);
  view.dispatch({ changes: { from: 0, insert: "x" } });
  vi.runAllTimers();
  expect(leave).toHaveBeenCalledTimes(1);
  expect(layerSlot.get(view.state)).toBe(codeColors);
});
