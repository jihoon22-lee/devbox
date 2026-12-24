/** The editor alone over a fake documents daemon, for the browser tests in `editor-page.ts`. Not in the product. */
import { undo } from "@codemirror/commands";
import { type EditorState, type Extension } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";
import "../../src/ui/tokens.css";
import "../../src/ui/global.css";
import { createRoot } from "react-dom/client";
import { EditorHost } from "../../src/features/documents/EditorHost";
import { layerSlot } from "../../src/features/documents/editorLayer";
import { keyId, memoryJournal } from "../../src/features/documents/offlineJournal";
import { useDocuments } from "../../src/features/documents/store";
import { FakeDocumentsDaemon } from "../../src/features/documents/test-daemon";
import { field, filter, guard, keys, listener, plugin, SafeWidget } from "../../src/features/notes/editor/guard";
import { editLayer } from "../../src/features/notes/editor/index";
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
for (const name of Object.keys(layers)) if (name !== "note") layers[name] = [guard, layers[name] ?? [], codeColors];

const key = { root: "vault", path: "note.md" };
const daemon = new FakeDocumentsDaemon();
const counts = { starts: 0, ends: 0, failed: 0 };
document.addEventListener("compositionstart", () => counts.starts++);
document.addEventListener("compositionend", () => counts.ends++);

function editor(): EditorView {
  const content = document.querySelector<HTMLElement>(".cm-content");
  const view = content && EditorView.findFromDOM(content);
  if (!view) throw new Error("No editor");
  return view;
}

const noteEditor = {
  async open(text: string, options: { layer?: string; readOnly?: boolean; zoom?: number } = {}) {
    const layer = layers[options.layer ?? "note"];
    if (!layer) throw new Error(`Unknown layer ${options.layer}`);
    if (options.zoom) document.documentElement.style.zoom = String(options.zoom);
    daemon.write(key, text);
    useDocuments.getState().connect(daemon, { journal: memoryJournal(), windowId: "main" });
    useDocuments.getState().open(key, { kind: "note" });
    await useDocuments.getState().settled();
    createRoot(document.getElementById("root") as HTMLElement).render(
      <EditorHost docKey={key} layer={layer} readOnly={options.readOnly} onLayerFailed={() => counts.failed++} />,
    );
    while (!document.querySelector(`.cm-content[aria-readonly="${!!options.readOnly}"]`))
      await new Promise((resolve) => requestAnimationFrame(resolve));
  },
  read() {
    const view = editor();
    return {
      text: view.state.doc.toString(),
      shown: [...view.contentDOM.querySelectorAll(".cm-line")].map((line) => line.textContent).join("\n"),
      saved: daemon.files.get(keyId(key))?.text ?? "",
      ...counts,
    };
  },
  emptied: () => layerSlot.get(editor().state) === codeColors,
  outside(text: string) {
    daemon.emit("documents.changed", { key, rev: daemon.write(key, text) });
  },
  undoAll() {
    const view = editor();
    while (undo(view));
    return view.state.doc.toString();
  },
};
export type NoteEditorPage = typeof noteEditor;
Object.assign(window, { noteEditor });
