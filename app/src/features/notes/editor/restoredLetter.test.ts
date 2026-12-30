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

test.each([
  ["apply", 1.25],
  ["apply", 1.5],
  ["anchor", 1.25],
  ["anchor", 1.5],
  ["anchorScroll", 1.25],
  ["anchorScrollAgain", 1.25],
  ["anchorWheel", 1.25],
  ["anchorSelection", 1.25],
  ["anchorComposing", 1.25],
  ["ordinary", 1.25],
  ["late", 1.25],
  ["wrong", 1.25],
  ["replaced", 1.25],
  ["stale", 1.25],
  ["scroll", 1.25],
  ["wheel", 1.25],
  ["selection", 1.25],
  ["composing", 1.25],
] as const)("the first source cursor after a long jump (%s, zoom %s)", async (action, zoom) => {
  const anchor = action.startsWith("anchor");
  const before = anchor ? "위\n".repeat(963) + "\n![그림](a.png)\n\n" + "위\n".repeat(34) : "위\n".repeat(1000);
  let extra = 0;
  let early = 0;
  // The picture above the viewport grows during the jump. CodeMirror keeps its first visible line
  // in place after the measure read. Observe that read without handling the scroll ourselves.
  const picture = EditorView.scrollHandler.of((view) => {
    if (anchor) {
      extra = 24;
      view.requestMeasure({
        read() {
          early = view.scrollDOM.scrollTop;
        },
      });
    }
    return false;
  });
  const pos = before.length;
  const doc = before + "여기\n" + "아래\n".repeat(150);
  const slot = new Compartment();
  const state = EditorState.create({
    doc,
    selection: { anchor: pos },
    extensions: [language, watchComposition, slot.of([]), picture],
  });
  ensureSyntaxTree(state, doc.length, 5000);
  const view = new EditorView({ parent: document.body, state: state.update({}).state });
  try {
    const { scrollDOM, contentDOM } = view;
    scrollDOM.style.overflowY = "auto";
    contentDOM.style.padding = "0";
    scrollDOM.style.position = "fixed";
    // The font changes in edit mode. The scroller's rounded offsetHeight changes the scale of a long jump.
    const line = () => (!anchor && slot.get(view.state) === editLayer ? 24 : 14);
    const height = () => line() * state.doc.lines + extra;
    const letter = () => (line() * 1000 + 2 + extra - scrollDOM.scrollTop) * zoom;
    Object.defineProperties(scrollDOM, {
      clientHeight: { value: 647 },
      offsetHeight: { value: 647 },
      clientWidth: { value: 600 },
      scrollHeight: { get: height },
    });
    Object.defineProperty(contentDOM, "offsetHeight", { get: height });
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      if (this === scrollDOM) return new DOMRect(0, 0, 600, zoom === 1.25 ? 809 : 970);
      if (this === contentDOM) return new DOMRect(0, -scrollDOM.scrollTop * zoom, 600, height() * zoom);
      if (this.classList.contains("cm-note-picture")) return new DOMRect(0, 0, 600, (14 + extra) * zoom);
      return new DOMRect(0, 0, 600, line() * zoom);
    });
    vi.spyOn(Range.prototype, "getClientRects").mockImplementation(function (this: Range) {
      const y = this.startContainer.textContent === "여기" ? letter() : 0;
      return [new DOMRect(50, y, 8, 14)] as unknown as DOMRectList;
    });
    scrollDOM.scrollTop = 14002 - 365;
    const place = editorPlace(view);
    expect(place).toEqual({ pos, y: 365 * zoom });
    if (action === "wrong") place.y -= 25;
    const effect = placeEffect(place, action === "ordinary" ? undefined : view);
    if (action === "stale") view.dispatch({ changes: { from: doc.length, insert: "!" } });
    const effects = [slot.reconfigure(editLayer), effect];
    // A later jump with the same numbers wins. It did not apply the source transition's effect.
    if (action === "replaced") effects.push(placeEffect(place));
    view.dispatch({ effects });
    view.lineBlockAtHeight(0);
    if (anchor) {
      expect(contentDOM.querySelector(".cm-note-picture")).not.toBeNull();
      expect(scrollDOM.scrollTop - early).toBeCloseTo(extra);
    }
    expect(Math.abs(letter() - place.y)).toBeGreaterThan(1.5);
    if (action === "scroll" || action.startsWith("anchorScroll")) scrollDOM.scrollTop += 1;
    if (action === "anchorScrollAgain") {
      // A second measurement must not adopt a user's scroll as the automatic correction.
      contentDOM.style.paddingBottom = "6px";
      view.requestMeasure();
      view.lineBlockAtHeight(0);
    }
    if (action === "wheel" || action === "anchorWheel")
      scrollDOM.dispatchEvent(new WheelEvent("wheel", { bubbles: true }));
    if (action === "selection" || action === "anchorSelection") view.dispatch({ selection: { anchor: pos } });
    if (action === "composing" || action === "anchorComposing")
      contentDOM.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
    const arrived = scrollDOM.scrollTop;
    if (action === "late") await Promise.resolve();
    keepPlace(view, place);
    if (action === "apply" || action === "anchor") {
      expect(Math.abs(letter() - place.y)).toBeLessThanOrEqual(1);
      expect(editorPlace(view)).toEqual(place);
      scrollDOM.scrollTop += 8;
      const moved = scrollDOM.scrollTop;
      keepPlace(view, place);
      expect(scrollDOM.scrollTop).toBe(moved);
    } else expect(scrollDOM.scrollTop).toBe(arrived);
  } finally {
    view.destroy();
  }
});
