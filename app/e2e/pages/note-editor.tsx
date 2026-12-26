/** The editor alone over a fake documents daemon, for the browser tests in `editor-page.ts`. Not in the product. */
import { isolateHistory, redoDepth, undo, undoDepth } from "@codemirror/commands";
import { forceParsing } from "@codemirror/language";
import { type EditorState, type Extension, Transaction } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";
import { createSlot } from "../../src/features/notes/database/slot";
import "../../src/ui/tokens.css";
import "../../src/ui/global.css";
import { createRoot } from "react-dom/client";
import { EditorHost } from "../../src/features/documents/EditorHost";
import { editing, editingSlot } from "../../src/features/documents/editorExtensions";
import { layerSlot } from "../../src/features/documents/editorLayer";
import { activeEditors } from "../../src/features/documents/editorStates";
import { keyId, memoryJournal } from "../../src/features/documents/offlineJournal";
import { useDocuments } from "../../src/features/documents/store";
import { folds } from "../../src/features/notes/editor/folds";
import {
  field,
  filter,
  guard,
  keys,
  listener,
  noteHost,
  plugin,
  SafeWidget,
} from "../../src/features/notes/editor/guard";
import { held } from "../../src/features/notes/editor/held";
import { editLayer } from "../../src/features/notes/editor/index";
import type { TextLink } from "../../src/features/notes/editor/links";
import { placed, start } from "../../src/features/notes/editor/touch";
import { noteLanguage } from "../../src/features/notes/markdown/language";
import { NoteBody } from "../../src/features/notes/NoteBody";
import { useNoteMode } from "../../src/features/notes/noteMode";
import { useNoteViews } from "../../src/features/notes/noteViews";
import { pasteImage } from "../../src/features/notes/pasteImage";
import { databasePage, drawLines, NotesWire } from "../../src/features/notes/test-wire";
import { ViewSwitch } from "../../src/features/notes/ViewSwitch";
import { RpcError } from "../../src/rpc/client";
import { RpcProvider } from "../../src/rpc/RpcProvider";
import { ToastHost } from "../../src/ui";
import { codeColors } from "../../src/ui/code/theme";

/** Every broken layer throws once the second composed syllable has begun. */
const reached = (state: EditorState) => state.doc.toString().includes("하나");
const fail = (): never => {
  throw new Error("broken on purpose");
};
const check = (state: EditorState) => {
  if (reached(state)) fail();
};

/** Drawn once; `draw` throws when `breaks` says so. */
class Probe extends SafeWidget {
  constructor(
    private readonly breaks: "draw" | "redraw" | "never",
    private readonly length: number,
    override readonly block = false,
    private readonly height = 0,
  ) {
    super();
  }
  draw() {
    if (this.breaks === "draw") fail();
    const dom = document.createElement(this.block ? "div" : "span");
    if (this.height) dom.style.height = `${this.height}px`;
    return dom;
  }
  override redraw() {
    if (this.breaks === "redraw" && this.length) fail();
    return true;
  }
  same(other: this) {
    return other.breaks === this.breaks && other.length === this.length && other.height === this.height;
  }
}

const decorated = (make: (state: EditorState) => DecorationSet) =>
  field<DecorationSet>({
    create: make,
    update: (_, tr) => make(tr.state),
    empty: Decoration.none,
    moved: (value, changes) => value.map(changes),
    provide: (own) => EditorView.decorations.from(own),
  });
const atEnd = (state: EditorState, probe: Probe) =>
  Decoration.set(Decoration.widget({ widget: probe, side: 1 }).range(state.doc.line(1).to));

const layers: Record<string, Extension> = {
  note: editLayer,
  source: codeColors,
  field: decorated((state) => {
    check(state);
    return Decoration.set(Decoration.line({ class: "probe" }).range(0));
  }),
  textField: field({
    create: () => 0,
    update: (value, tr) => {
      check(tr.state);
      return value;
    },
    empty: 0,
    moved: (value) => value,
  }),
  pluginUpdate: plugin(() => ({ update: (update) => check(update.state) })),
  decorations: plugin((view) => ({ view }), {
    decorations: ({ view }) => {
      check(view.state);
      return Decoration.none;
    },
  }),
  toDOM: decorated((state) => (reached(state) ? atEnd(state, new Probe("draw", 0)) : Decoration.none)),
  updateDOM: decorated((state) => atEnd(state, new Probe("redraw", reached(state) ? state.doc.length : 0))),
  listener: listener((update) => check(update.state)),
  filter: filter((tr) => {
    check(tr.state);
    return tr;
  }),
  key: keys([
    {
      any: (view) => {
        check(view.state);
        return false;
      },
    },
  ]),
  pluginBlock: plugin((view) => ({ view }), {
    decorations: ({ view }) =>
      reached(view.state)
        ? Decoration.set(Decoration.widget({ widget: new Probe("never", 0, true), block: true, side: 1 }).range(0))
        : Decoration.none,
  }),
  // The block far down is drawn only when it is scrolled to.
  scrolled: decorated((state) =>
    Decoration.set(
      Decoration.widget({ widget: new Probe("draw", 0, true), block: true, side: 1 }).range(state.doc.length),
    ),
  ),
};
for (const name of Object.keys(layers))
  if (name !== "note" && name !== "source") layers[name] = [guard, layers[name] ?? [], codeColors];

/** Each note that is opened is another one, which this window has never shown. */
let key = { root: "vault", path: "note.md" };
let opened = 0;
const other = { root: "vault", path: "other.md" };
const wire = new NotesWire();
const image = () => {
  const canvas = document.createElement("canvas");
  canvas.width = 280;
  canvas.height = 120;
  canvas.getContext("2d")?.fillRect(0, 0, 280, 120);
  return '<img alt="그림" src="' + canvas.toDataURL() + '">';
};
let idCheck: Promise<void> | undefined;
let releaseId: (() => void) | undefined;
wire.handlers["notes.database_view"] = async ({ view, at }) => {
  if ((at as { by: string }).by === "id") {
    await idCheck;
    throw new RpcError("notes.not_found");
  }
  return databasePage(key.path, view);
};
wire.handlers["notes.render"] = (params) =>
  String(params.text).includes("~~~devbox-db")
    ? { html: '<pre><code class="language-devbox-db"></code></pre>', mermaid: [] }
    : String(params.text).startsWith("![")
      ? { html: image(), mermaid: [] }
      : drawLines(params);
let copied = "";
const daemon = wire.docs;
const counts = { starts: 0, ends: 0, failed: 0 };
document.addEventListener("compositionstart", () => counts.starts++);
document.addEventListener("compositionend", () => counts.ends++);

function shownEditor(): EditorView | null {
  const content = document.querySelector<HTMLElement>(".cm-content");
  return content && EditorView.findFromDOM(content);
}
function editor(): EditorView {
  const view = shownEditor();
  if (!view) throw new Error("No editor");
  return view;
}

/** The body of a note with the buttons of its views. A fake `notes.render` draws what is read. */
function Views({ path, notes = ["배포 절차", "배포 기록"] }: { path: string; notes?: readonly string[] }) {
  const { mode, failed } = useNoteMode(path);
  return (
    <RpcProvider client={wire.client}>
      <div style={{ height: "100%", display: "flex", flexDirection: "column" }}>
        <ViewSwitch mode={mode} off={() => undefined} onChoose={(next) => useNoteViews.getState().choose(path, next)} />
        <NoteBody
          path={path}
          candidates={notes.map((title) => ({ path: `${title}.md`, title }))}
          mode={mode}
          failed={failed}
          preview={false}
          ratio={0.5}
          onRatio={() => {}}
          outline={!!shownWith.outline}
          backlinks={false}
          onOpen={() => {}}
        />
        <ToastHost />
      </div>
    </RpcProvider>
  );
}

interface Options {
  layer?: string;
  readOnly?: boolean;
  zoom?: number;
  /** With the three views of a note around the editor, which has the layer of notes then. */
  views?: boolean;
  outline?: boolean;
  /** The app has just made this note. Only with `views`. */
  made?: boolean;
  /** The names that `[[` offers. Only with `views`. */
  notes?: readonly string[];
}
const followed: TextLink[] = [];
const counted = new WeakSet<EditorView>();
let transactions = 0;
let writes = 0;
/** One object for all notes, as in the app. */
const extensions = [
  placed,
  folds,
  held,
  noteHost.of({
    database: createSlot(),
    newDatabase() {},
    source() {},
    docId: () => useDocuments.getState().find(key)?.id,
    async render() {
      const template = document.createElement("template");
      template.innerHTML = image();
      return template.content;
    },
    copy(text) {
      copied = text;
    },
    leave() {},
    follow: (link) => followed.push(link),
    say() {},
    menu() {},
  }),
];
const root = createRoot(document.getElementById("root") as HTMLElement);
let shownWith: Options = {};
const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
const area = document.createElement("textarea");
const clock = Date.now;

/** Shows this note, or nothing at all, and waits until the editor has it. */
async function show(note: typeof key | undefined) {
  const { layer: name = "note", readOnly, views } = shownWith;
  const layer = layers[name];
  if (!layer) throw new Error(`Unknown layer ${name}`);
  root.render(
    note &&
      (views ? (
        <Views path={note.path} notes={shownWith.notes} />
      ) : (
        <EditorHost
          docKey={note}
          languageSupport={noteLanguage}
          start={start}
          extensions={extensions}
          layer={layer}
          readOnly={readOnly}
          onLayerFailed={() => counts.failed++}
        />
      )),
  );
  const id = note && useDocuments.getState().find(note)?.id;
  const drawn = () =>
    id
      ? activeEditors.has(id) && !!document.querySelector(`.cm-content[aria-readonly="${!!readOnly}"]`)
      : !shownEditor();
  do await frame();
  while (!drawn());
}

const noteEditor = {
  async open(text: string, options: Options = {}) {
    shownWith = options;
    if (options.zoom) {
      // Both, as `setUiScale` has it.
      document.documentElement.style.zoom = String(options.zoom);
      document.documentElement.style.setProperty("--ui-zoom", String(options.zoom));
    }
    if (opened++) key = { root: "vault", path: `note-${opened}.md` };
    else {
      daemon.write(other, "다른 노트");
      useDocuments.getState().connect(daemon, { journal: memoryJournal(), windowId: "main" });
      useDocuments.getState().open(other, { kind: "note" });
    }
    // Picture widgets can request a render during the first layout, before
    // the provider's passive effect. The app has a session before opening a note.
    if (options.views) wire.client.start();
    if (options.made) useNoteViews.getState().settle(key.path, true);
    daemon.write(key, text);
    useDocuments.getState().open(key, { kind: "note" });
    await useDocuments.getState().settled();
    await show(key);
    Object.assign(counts, { starts: 0, ends: 0, failed: 0 });
  },
  copied: () => copied,
  saves: () => daemon.count("documents.save"),
  lock(locked: boolean) {
    editor().dispatch({ effects: editingSlot.reconfigure(editing(locked, "노트 편집기")) });
  },
  async upload() {
    await pasteImage(editor(), new Blob(["test"], { type: "image/png" }), {
      notePath: key.path,
      attach: async () => ({ path: "test.png", markdown: "![test](test.png)" }),
      onError(message) {
        throw Error(message);
      },
    });
  },
  storedText: () => useDocuments.getState().find(key)?.text,
  holdIdCheck(hold: boolean) {
    if (hold)
      idCheck = new Promise<void>((resolve) => {
        releaseId = resolve;
      });
    else {
      releaseId?.();
      idCheck = undefined;
    }
  },
  databaseInput() {
    const host = editor().contentDOM.querySelector("[data-database-host]")!;
    const input = document.createElement("input");
    input.setAttribute("aria-label", "시험 입력");
    host.append(input);
  },
  databaseHistory() {
    const view = editor();
    const snapshot = () => ({
      text: view.state.doc.toString(),
      selection: view.state.selection.toJSON(),
      undo: undoDepth(view.state),
      redo: redoDepth(view.state),
    });
    const before = snapshot();
    const steps = ["historyUndo", "historyRedo"].map((inputType) => {
      const cancelled = !view.contentDOM.dispatchEvent(
        new InputEvent("beforeinput", { inputType, bubbles: true, cancelable: true }),
      );
      return { cancelled, after: snapshot() };
    });
    return { before, steps };
  },
  reverseMatch() {
    const view = editor();
    const { from, to } = view.state.selection.main;
    view.dispatch({ selection: { anchor: to, head: from }, userEvent: "select.search" });
  },
  focus: () => editor().focus(),
  /** Another text in the same editor, not to be undone. `¦` is the cursor, two of them are a selection. */
  async put(marked: string) {
    const view = editor();
    const [before = "", inside = "", after] = marked.split("¦");
    const text = before + inside + (after ?? "");
    view.dispatch({
      changes: { from: 0, to: view.state.doc.length, insert: text },
      selection: { anchor: before.length, head: before.length + (after === undefined ? 0 : inside.length) },
      annotations: [Transaction.addToHistory.of(false), isolateHistory.of("full")],
      scrollIntoView: true,
    });
    forceParsing(view, text.length, 5000);
    view.focus();
    Object.assign(counts, { starts: 0, ends: 0 });
    await frame();
  },
  /** The text with the cursor or the selection in it, as `put` takes it. */
  marked() {
    const { doc, selection } = editor().state;
    const { from, to, empty } = selection.main;
    return `${doc.sliceString(0, from)}¦${empty ? "" : `${doc.sliceString(from, to)}¦`}${doc.sliceString(to)}`;
  },
  /** The same text in a plain field, to compare what an input method does there. */
  plainField(marked: string | null) {
    if (marked === null) return area.remove();
    area.value = marked.replaceAll("¦", "");
    document.body.append(area);
    area.focus();
    area.setSelectionRange(marked.indexOf("¦"), marked.indexOf("¦"));
    Object.assign(counts, { starts: 0, ends: 0 });
  },
  /** The links that were opened since this was asked last. */
  followed: () => followed.splice(0),
  /** How many transactions the editor on screen has had since this was asked last. */
  transactions() {
    const view = editor();
    if (!counted.has(view)) {
      const { update } = view;
      view.update = (all) => {
        writes += all.filter((tr) => tr.docChanged).length;
        transactions += all.length;
        update.call(view, all);
      };
      counted.add(view);
      transactions = 0;
    }
    writes = 0;
    const had = transactions;
    transactions = 0;
    return had;
  },
  writes: () => writes,
  /** Where the letter at `at` is on the screen. */
  letter(at: number) {
    const { left = 0, top = 0, bottom = 0 } = editor().coordsAtPos(at, 1) ?? {};
    return { left, top, bottom, middle: (top + bottom) / 2 };
  },
  /** The parser is given 20 ms a key. Now the clock says they are over at its second look. */
  late(on: boolean) {
    let ahead = 0;
    Date.now = on ? () => clock() + (ahead += 30) : clock;
  },
  showNote: () => show(key),
  showOther: () => show(other),
  closePane() {
    // The composition watcher sends the last end after the editor has left the document.
    const { contentDOM } = editor();
    contentDOM.addEventListener(
      "compositionend",
      () => {
        if (!contentDOM.isConnected) counts.ends++;
      },
      { once: true },
    );
    return show(undefined);
  },
  read() {
    // After `closePane` only the store and the disk are left.
    const view = shownEditor();
    return {
      text: view?.state.doc.toString() ?? "",
      shown: [...(view?.contentDOM.querySelectorAll(".cm-line") ?? [])].map((line) => line.textContent).join("\n"),
      stored: useDocuments.getState().find(key)?.text ?? "",
      saved: daemon.files.get(keyId(key))?.text ?? "",
      state: useDocuments.getState().find(key)?.state,
      ...counts,
    };
  },
  emptied: () => layerSlot.get(editor().state) === codeColors,
  outside(text: string) {
    daemon.emit("documents.changed", { key, rev: daemon.write(key, text) });
  },
  /**
   * What a rewrite of the daemon does (`handleRewrite`): the text of the store changes and is saved at once.
   * A pair is what is found and what stands there then; nothing to find is the end of the note.
   */
  rewrite(pairs: readonly (readonly [string, string])[]) {
    const store = useDocuments.getState();
    let text = store.find(key)?.text ?? "";
    for (const [found, put] of pairs) {
      if (!text.includes(found)) throw new Error(`Not in the note: ${found}`);
      text = found ? text.replace(found, put) : text + put;
    }
    store.replace(key, text);
    store.save(key);
  },
  /** Another window takes the right to edit. */
  async take() {
    const leaseId = useDocuments.getState().find(key)?.leaseId;
    if (!leaseId) throw new Error("No lease");
    await daemon.call("documents.take", { key, windowId: "other" });
    daemon.emit("documents.lease_lost", { key, leaseId });
    while (!document.querySelector('.cm-content[aria-readonly="true"]')) await frame();
  },
  breakHistory() {
    editor().dispatch({ annotations: isolateHistory.of("full") });
  },
  undoOnce() {
    const view = editor();
    undo(view);
    return view.state.doc.toString();
  },
  undoAll() {
    const view = editor();
    while (undo(view));
    return view.state.doc.toString();
  },
};
export type NoteEditorPage = typeof noteEditor;
Object.assign(window, { noteEditor });
