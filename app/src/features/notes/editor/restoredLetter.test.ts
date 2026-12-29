import { ensureSyntaxTree } from "@codemirror/language";
import { Compartment, EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { expect, test, vi } from "vitest";
import { watchComposition } from "../../documents/composition";
import { noteLanguage } from "../markdown/language";
import { editorPlace, keepPlace, placeEffect } from "../viewPlace";
import { editLayer } from "./index";

const language = await noteLanguage();
const definition = JSON.stringify({ id: "ops", columns: Array.from({ length: 20 }, (_, i) => String(i)) }, null, 2);
const database = "~~~devbox-db\n" + definition + "\n~~~";
const body = "다른 문단\n\n".repeat(60);

test.each([
  "top",
  "bottom",
  "partial",
  "scroll",
  "selection",
  "refresh",
  "composing",
  "borrowed",
  "miss",
  "wrongEnd",
  "outside",
  "missing",
] as const)("a database first replaces its taller source and then loads rows (%s)", (action) => {
  const bottom = action === "bottom";
  const doc = bottom ? body + "읽던 글\n\n" + database + "\n\n끝" : "위\n\n" + database + "\n\n읽던 글\n\n" + body;
  const pos = doc.indexOf("읽던 글");
  const slot = new Compartment();
  // jsdom needs a scroll destination for the real CodeMirror scroll effect.
  const scroll = EditorView.scrollHandler.of((view, range, { yMargin }) => {
    const line = view.viewportLineBlocks.find(({ from }) => from === range.head);
    if (!line) return false;
    view.scrollDOM.scrollTop = line.top + 2 - yMargin;
    return true;
  });
  const state = EditorState.create({
    doc,
    selection: { anchor: pos },
    extensions: [language, watchComposition, slot.of([]), scroll],
  });
  ensureSyntaxTree(state, doc.length, 5000);
  const view = new EditorView({ parent: document.body, state: state.update({}).state });
  try {
    const { scrollDOM, contentDOM } = view;
    scrollDOM.style.overflowY = "auto";
    contentDOM.style.padding = "0";
    const height = 500;
    let size = database.split("\n").length * 14;
    const text = state.doc.lines * 14 - size;
    let offset = 0;
    Object.defineProperties(scrollDOM, {
      clientHeight: { value: height },
      clientWidth: { value: 600 },
      scrollHeight: { get: () => text + size },
      scrollTop: {
        get: () => offset,
        set: (y: number) => {
          offset = Math.max(0, Math.min(y, scrollDOM.scrollHeight - height));
        },
      },
    });
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      if (this === scrollDOM) return new DOMRect(0, 0, 600, height);
      if (this === contentDOM) return new DOMRect(0, -offset, 600, text + size);
      return new DOMRect(0, 0, 600, this.classList.contains("cm-note-database") ? size : 14);
    });
    const letter = () => view.lineBlockAt(pos).top + 2 - offset;
    const coords = view.coordsAtPos.bind(view);
    vi.spyOn(view, "coordsAtPos").mockImplementation((at, side) =>
      at === pos ? new DOMRect(0, letter(), 1, 14) : coords(at, side),
    );
    scrollDOM.scrollTop = letter() - 250;
    const place = editorPlace(view);
    expect(place).toEqual({ pos, y: 250 });
    size = 26;
    view.dispatch({ effects: [slot.reconfigure(editLayer), placeEffect(place)] });
    view.lineBlockAtHeight(0);
    expect(contentDOM.querySelector(".cm-note-database")).not.toBeNull();
    expect(offset).toBe(bottom ? scrollDOM.scrollHeight - height : 0);
    expect(letter()).toBe(bottom ? 420 : 70);
    if (action === "borrowed") view.dispatch({ selection: { anchor: pos + 1 } });
    if (action === "miss") scrollDOM.scrollTop += 1;
    if (action === "missing") vi.mocked(view.coordsAtPos).mockReturnValueOnce(null);
    const y = action === "wrongEnd" ? 30 : action === "outside" ? 600 : place.y;
    keepPlace(view, { pos, y });
    if (action === "scroll") scrollDOM.scrollTop += 30;
    if (action === "selection") view.dispatch({ selection: { anchor: pos + 1 } });
    if (action === "refresh") view.dispatch({ changes: { from: doc.length, insert: "!" } });
    if (action === "composing") contentDOM.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
    const before = offset;
    const resize = (rows: number) => {
      size = 26 + rows;
      view.requestMeasure();
      view.lineBlockAtHeight(0);
    };
    if (action === "partial") {
      resize(80);
      expect(offset).toBe(0);
      expect(letter()).toBe(150);
      expect(editorPlace(view)).toEqual(place);
    }
    resize(300);
    if (action === "top" || bottom || action === "partial") {
      expect(letter()).toBe(place.y);
      expect(editorPlace(view)).toEqual(place);
      // Returning by hand to the original, clipped offset must count as a move.
      scrollDOM.scrollTop += bottom ? -170 : 180;
      scrollDOM.dispatchEvent(new Event("scroll"));
      expect(editorPlace(view)).toEqual({ pos, y: bottom ? 420 : 70 });
    } else expect(offset).toBe(before);
  } finally {
    view.destroy();
  }
});
