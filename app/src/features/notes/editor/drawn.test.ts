import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import { Compartment, EditorState, RangeSet } from "@codemirror/state";
import { drawSelection, EditorView } from "@codemirror/view";
import { afterEach, expect, test, vi } from "vitest";
import { watchComposition } from "../../documents/composition";
import { noteLanguage } from "../markdown/language";
import { editorPlace, keepPlace } from "../viewPlace";
import { blocks, drawnAt, hiddenAt } from "./blocks";
import { DatabaseBox } from "./drawn/database";
import { setFold } from "./folds";
import { editLayer } from "./index";

const render = vi.hoisted(() =>
  vi.fn(async (source: string) => {
    const svg = document.createDocumentFragment();
    svg.append(source);
    return { svg };
  }),
);
vi.mock("../diagram", () => ({ drawDiagram: render }));

afterEach(() => {
  vi.useRealTimers();
  render.mockClear();
});
const label = (dom: Element) => dom.firstElementChild?.shadowRoot?.textContent ?? dom.textContent;
const language = await noteLanguage();
function stateOf(doc: string, locked = false) {
  const state = EditorState.create({ doc, extensions: [language, blocks, EditorState.readOnly.of(locked)] });
  ensureSyntaxTree(state, state.doc.length, 5000);
  return state.update({}).state;
}

function decorations(state: EditorState) {
  const view = { state } as EditorView;
  return state.facet(EditorView.decorations).map((set) => (typeof set === "function" ? set(view) : set));
}

function widgets(state: EditorState) {
  const result = [];
  for (const at = RangeSet.iter(decorations(state)); at.value; at.next()) {
    const widget = at.value.spec.widget;
    if (widget) result.push({ widget, line: state.doc.lineAt(at.from).number, replaces: at.from < at.to });
  }
  return result;
}

test.each([
  ["images", ["1 Picture", "3 Picture", "5 Picture", "9 Picture"]],
  ["fences", ["1 Copy +", "10 Diagram", "14 Diagram"]],
  ["fence-open", []],
  ["database", ["1 DatabaseBox", "15 Copy +", "21 DatabaseBox"]],
] as const)("only standalone pictures and closed top-level fences of %s are drawn", (name, want) => {
  const doc = readFileSync(
    resolve(__dirname, "../../../../../crates/notes/tests/fixtures/awkward", name + ".md"),
    "utf8",
  );
  expect(
    widgets(stateOf(doc)).map(
      ({ line, widget, replaces }) => line + " " + widget.constructor.name + (replaces ? "" : " +"),
    ),
  ).toEqual(want);
});

test("only the middle line, with the picture below the source when entered", () => {
  const state = stateOf("글\n![설명](주소)\n글\n\n![글][이름]\n[![글](주소)](링크)\n- ![목록](주소)\n> ![인용](주소)");
  const { from, to } = state.doc.line(2);
  expect(widgets(state)).toHaveLength(1);
  expect(drawnAt(state, from)).toEqual({ from, to });
  const opened = state.update({ selection: { anchor: to } }).state;
  expect(drawnAt(opened, to)).toBeNull();
  expect(widgets(opened)).toMatchObject([{ line: 2, replaces: false }]);
});

test("a database reads a JSON id only, stays drawn, and mermaid takes no other words", () => {
  const state = stateOf(
    '~~~devbox-db more\n{"id":"ops"}\n~~~\n~~~devbox-db\nid: ops\n~~~\n~~~mermaid more\nhello\n~~~',
  );
  const boxes = widgets(state);
  expect(boxes.map(({ widget }) => (widget instanceof DatabaseBox ? widget.id : widget.constructor.name))).toEqual([
    "ops",
    null,
    "Copy",
  ]);
  expect(drawnAt(state.update({ selection: { anchor: 2 } }).state, 2)).toEqual(drawnAt(state, 2));
});

test("a diagram keeps its element, waits for the last edit, and drops a late answer", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const state = stateOf("앞\n\n~~~mermaid\ngraph TD; A-->B\n~~~\n");
  const view = new EditorView({ parent: document.body, state });
  try {
    const painted = () => view.dom.querySelector(".cm-note-diagram")!;
    const first = painted();
    await vi.advanceTimersByTimeAsync(0);
    expect(label(first)).toBe("graph TD; A-->B");
    const at = state.doc.line(4).to;
    view.dispatch({ selection: { anchor: at } });
    let late!: (value: { svg: DocumentFragment }) => void;
    render.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          late = resolve;
        }),
    );
    const type = (insert: string) => view.dispatch(view.state.replaceSelection(insert));
    type("1");
    await vi.advanceTimersByTimeAsync(300);
    expect(render).toHaveBeenCalledTimes(2);
    type("2");
    const svg = document.createDocumentFragment();
    svg.append("old");
    late({ svg });
    await vi.advanceTimersByTimeAsync(299);
    expect(label(painted())).toContain("A-->B");
    expect(painted()).toBe(first);
    expect(render).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(1);
    expect(label(first)).toBe("graph TD; A-->B12");
    view.setState(state);
    expect(label(painted())).toBe("graph TD; A-->B");
    expect(render).toHaveBeenCalledTimes(3);
  } finally {
    view.destroy();
    vi.useRealTimers();
  }
});

test("an edit back to cached A still waits 300 ms after B", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const state = stateOf("~~~mermaid\ngraph TD; A-->CachedA\n~~~\n");
  const view = new EditorView({ parent: document.body, state });
  try {
    await vi.advanceTimersByTimeAsync(0);
    const to = state.doc.line(2).to;
    const edit = (insert: string) =>
      view.dispatch({ changes: { from: to - 1, to, insert }, selection: { anchor: to } });
    edit("B");
    await vi.advanceTimersByTimeAsync(300);
    const dom = view.dom.querySelector(".cm-note-diagram")!;
    expect(label(dom)).toContain("CachedB");
    edit("A");
    await vi.advanceTimersByTimeAsync(299);
    expect(label(dom)).toContain("CachedB");
    await vi.advanceTimersByTimeAsync(1);
    expect(label(dom)).toContain("CachedA");
    expect(render).toHaveBeenCalledTimes(2);
  } finally {
    view.destroy();
  }
});

test("the copy button follows a locked cursor without hovering", () => {
  const view = new EditorView({ parent: document.body, state: stateOf("위\n\n~~~js\n글\n~~~\n", true) });
  try {
    const button = () => view.dom.querySelector(".cm-note-copy");
    view.dispatch({ selection: { anchor: view.state.doc.line(4).from } });
    expect(button()).toHaveAttribute("data-inside");
    view.dispatch({ selection: { anchor: 0, head: view.state.doc.length } });
    expect(button()).not.toHaveAttribute("data-inside");
    view.dispatch({ selection: { anchor: 0 } });
    expect(button()).not.toHaveAttribute("data-inside");
  } finally {
    view.destroy();
  }
});

test("two copies have local marker, style and title references even after folding the first", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const template = document.createElement("template");
  template.innerHTML =
    '<svg id="chart" aria-labelledby="title" aria-describedby="details"><style>#chart path{marker-end:url(#arrow)}</style><title id="title">name</title><desc id="details">description</desc><defs><marker id="arrow"></marker></defs><path marker-end="url(#arrow)"></path></svg>';
  render.mockResolvedValueOnce({ svg: template.content });
  const block = "\n~~~mermaid\ngraph TD; same-->chart\n~~~\n";
  const view = new EditorView({ parent: document.body, state: stateOf("# 처음" + block + "# 다음" + block) });
  try {
    await vi.advanceTimersByTimeAsync(0);
    const copies = () =>
      [...view.dom.querySelectorAll(".cm-note-diagram")].map((dom) => {
        const root = dom.firstElementChild?.shadowRoot ?? dom;
        const svg = root.querySelector("svg")!;
        const scope = svg.getRootNode() as Document | ShadowRoot;
        for (const attr of ["aria-labelledby", "aria-describedby"]) {
          expect(scope.getElementById(svg.getAttribute(attr)!)).toBe(
            svg.querySelector(attr === "aria-labelledby" ? "title" : "desc"),
          );
        }
        const marker = svg.querySelector("marker")!;
        expect(scope.getElementById(marker.id)).toBe(marker);
        expect(svg.querySelector("path")?.getAttribute("marker-end")).toBe("url(#" + marker.id + ")");
        expect(svg.querySelector("style")?.textContent).toContain(
          "#" + svg.id + " path{marker-end:url(#" + marker.id + ")}",
        );
        return svg;
      });
    expect(copies()).toHaveLength(2);
    view.dispatch({ effects: setFold.of({ at: 0, closed: true }) });
    expect(copies()).toHaveLength(1);
    expect(render).toHaveBeenCalledOnce();
  } finally {
    view.destroy();
  }
});

test("typing leaves distant line and copy decorations separate from block replacements", () => {
  const part = [
    "~~~text\n한 줄\n~~~",
    "> [!note]- 제목\n> 접은 글",
    "![그림](a.png)",
    '~~~devbox-db\n{"id":"ops"}\n~~~',
    "| a | b |\n| --- | --- |\n| 1 | 2 |",
    "~~~mermaid\ngraph TD\nA --> B\n~~~",
  ].join("\n\n");
  const gap = ("가나다 ".repeat(20) + "\n\n").repeat(500);
  const doc = [part, gap, "여기", gap, part].join("\n\n");
  const at = doc.indexOf("여기") + 2;
  const start = stateOf(doc);
  const changed = start.update({ changes: { from: at, insert: "한" }, selection: { anchor: at + 1 } }).state;
  ensureSyntaxTree(changed, changed.doc.length, 5000);
  for (const state of [start, changed.update({}).state]) {
    const names = widgets(state).map(({ widget }) => widget.constructor.name);
    const group = ["Copy", "Picture", "DatabaseBox", "Cells", "Diagram"];
    expect(names).toEqual([...group, ...group]);
    for (const set of decorations(state)) {
      if (!set.size) continue;
      const first = set.iter();
      const point = first.from === first.to;
      // RangeSet.compare can skip shared chunks only if no point in them covers text.
      for (const item = set.iter(); item.value; item.next()) expect(item.from === item.to).toBe(point);
    }
  }
});

test("watching for wheel and touch never blocks scrolling and ends with the edit layer", () => {
  const slot = new Compartment();
  const view = new EditorView({ parent: document.body, doc: "글", extensions: [language, slot.of([])] });
  try {
    const add = vi.spyOn(view.dom, "addEventListener");
    const remove = vi.spyOn(view.dom, "removeEventListener");
    view.dispatch({ effects: slot.reconfigure(editLayer) });
    view.dispatch({ effects: slot.reconfigure([]) });
    for (const name of ["wheel", "touchstart"]) {
      const watched = add.mock.calls.find(([type]) => type === name);
      expect(watched?.[2]).toMatchObject({ capture: true, passive: true });
      expect(remove).toHaveBeenCalledWith(name, watched?.[1], watched?.[2]);
    }
  } finally {
    view.destroy();
  }
});

test.each([
  ["still", 160, 0],
  ["still", 15, 0],
  ["restored", 160, 14],
  ["restored", 15, -51],
  ["gap", 15, 14],
  ["gapScroll", 15, 14],
  ["gapSelection", 15, 14],
  ["gapStillMissing", 15, 14],
  ["gapParse", 15, 14],
  ["gapParseScroll", 15, 14],
  ["gapParseSelection", 15, 14],
  ["gapParseMissing", 15, 14],
  ["foldTitle", 15, 14],
  ["foldBody", 15, -35],
  ["restoreFocus", 15, 14],
  ["focus", 15, 14],
  ["navigate", 15, 14],
  ["wheel", 15, 14],
  ["touchstart", 15, 14],
  ["pointerdown", 15, 14],
  ["keydown", 15, 14],
  ["focusout", 15, 14],
  ["selection", 15, 14],
  ["scrolled", 160, 14],
  ["scrolled", 15, -51],
  ["composing", 160, 14],
  ["composing", 15, -51],
] as const)("a late parse above the restored heading while %s (%i lines, %i px)", (action, lines, shift) => {
  // Beyond the initial parse, a tall fence becomes one widget. Both viewports are far from the fence.
  const prefix = "앞 문단\n\n".repeat(640);
  const fence = `~~~mermaid\ngraph TD\n${"  A --> B\n".repeat(lines)}~~~\n\n`;
  const above = prefix + fence + "가운데\n\n".repeat(180);
  const folding = action === "foldTitle" || action === "foldBody";
  const doc = above + "## 읽던 제목\n\n본문\n\n## 다음 제목\n\n" + "아래\n\n".repeat(300);
  // Give jsdom a real scroll destination for an effects-only heading jump.
  const navigate = EditorView.scrollHandler.of((view, range, { yMargin }) => {
    if (action !== "navigate") return false;
    const line = view.viewportLineBlocks.find(({ from }) => from === range.head);
    if (!line) return false;
    view.scrollDOM.scrollTop = line.top - yMargin;
    return true;
  });
  const view = new EditorView({
    parent: document.body,
    doc,
    extensions: [language, drawSelection(), watchComposition, editLayer, navigate],
  });
  try {
    const { scrollDOM, contentDOM } = view;
    scrollDOM.style.overflowY = "auto";
    contentDOM.style.padding = "0";
    Object.defineProperties(scrollDOM, {
      clientHeight: { value: 240 },
      clientWidth: { value: 600 },
      scrollHeight: { get: () => view.contentHeight },
    });
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      if (this === scrollDOM) return new DOMRect(0, 0, 600, 240);
      if (this === contentDOM) return new DOMRect(0, -scrollDOM.scrollTop, 600, view.contentHeight);
      return new DOMRect(0, 0, 600, 14);
    });
    const at = above.length;
    const top = () => view.lineBlockAt(at).top;
    scrollDOM.scrollTop = top();
    view.lineBlockAtHeight(0);
    expect(contentDOM).toHaveTextContent("읽던 제목");
    expect(drawnAt(view.state, prefix.length)).toBeNull();

    // jsdom has no layout. The parser can add heading padding or move the letter
    // upwards relative to the block CodeMirror anchors. Offsets are in screen pixels.
    const pos = action === "foldBody" ? doc.indexOf("본문") : at;
    const zoom = 1.25;
    const place = { pos, y: 2 + (view.lineBlockAt(pos).top - top()) * zoom };
    const letter = (scroll: number) =>
      place.y + (top() - scroll) * zoom + (drawnAt(view.state, prefix.length) ? shift : 0);
    const gap = action.startsWith("gap");
    const later = action.startsWith("gapParse");
    let missing = false;
    let misses = 0;
    if (shift) {
      vi.spyOn(view, "scaleY", "get").mockReturnValue(zoom);
      const coords = view.coordsAtPos.bind(view);
      vi.spyOn(view, "coordsAtPos").mockImplementation((pos, side) => {
        const measured = coords(pos, side);
        if (pos !== place.pos) return measured;
        if (!missing) return new DOMRect(0, letter(scrollDOM.scrollTop), 1, 14);
        misses++;
        return null;
      });
      keepPlace(view, place, action === "restoreFocus");
    }
    if (gap) missing = true;
    else if (folding) view.dispatch({ effects: setFold.of({ at, closed: true }) });
    else if (action === "focus" || action === "restoreFocus") view.focus();
    else if (action === "navigate")
      view.dispatch({ effects: EditorView.scrollIntoView(at, { y: "start", yMargin: 40 }) });
    else if (action === "scrolled") scrollDOM.scrollTop += 900;
    else if (action === "composing")
      contentDOM.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
    else if (action === "selection") view.dispatch({ selection: { anchor: 0 } });
    else if (action !== "still" && action !== "restored") scrollDOM.dispatchEvent(new Event(action, { bubbles: true }));
    const before = scrollDOM.scrollTop;
    ensureSyntaxTree(view.state, later ? at + 100 : doc.length, 5000);
    view.dispatch({});
    // Read the DOM before another frame or any geometry query that would flush the pending measure.
    const after = scrollDOM.scrollTop;
    expect(drawnAt(view.state, prefix.length)).not.toBeNull();
    if (folding) expect(hiddenAt(view.state, pos)?.at).toBe(at);
    if (gap) {
      // A virtual gap can still occupy the target after the large block correction.
      expect(misses).toBe(1);
      expect(Math.abs(top() - after)).toBeLessThanOrEqual(1);
      if (action === "gapScroll") scrollDOM.scrollTop += 70;
      if (action === "gapSelection") view.dispatch({ selection: { anchor: 0 } });
      let stopped = scrollDOM.scrollTop;
      missing = action === "gapStillMissing" || later;
      view.lineBlockAtHeight(0);
      if (later) {
        // The source line is inside the viewport but has no geometry until the next parse.
        expect(misses).toBe(2);
        expect(scrollDOM.scrollTop).toBe(stopped);
        if (action === "gapParseScroll") scrollDOM.scrollTop += 70;
        if (action === "gapParseSelection") view.dispatch({ selection: { anchor: 0 } });
        stopped = scrollDOM.scrollTop;
        missing = action === "gapParseMissing";
        const previous = syntaxTree(view.state);
        ensureSyntaxTree(view.state, doc.length, 5000);
        view.dispatch({});
        expect(syntaxTree(view.state)).not.toBe(previous);
      }
      const settled = scrollDOM.scrollTop;
      if (action === "gap" || action === "gapParse") {
        expect(Math.abs(letter(settled) - place.y)).toBeLessThanOrEqual(1);
        expect(editorPlace(view)).toEqual(place);
      } else expect(settled).toBe(stopped);
      if (missing) {
        view.lineBlockAtHeight(0);
        expect(misses).toBe(later ? 3 : 2);
      }
    } else if (action === "restored" || action === "foldTitle" || action === "restoreFocus") {
      expect(Math.abs(letter(after) - place.y)).toBeLessThanOrEqual(1);
      expect(editorPlace(view)).toEqual(place);
    } else if (action === "scrolled" || action === "composing") {
      expect(after).toBe(before);
    } else {
      expect(contentDOM).toHaveTextContent("읽던 제목");
      expect(Math.abs(top() - after - (action === "navigate" ? 40 : 0))).toBeLessThanOrEqual(1);
    }
    expect(view.state.selection.main.head).toBe(0);
  } finally {
    view.destroy();
  }
});

const simpleResizes = ["grow", "shrink", "unplaced", "borrowed", "viewport"] as const;
const resizeStops = ["scroll", "wheel", "selection", "edit", "composing", "jump"] as const;
const dualResizes = ["dual", "dualSteps", "dualScroll", "dualReturn", "dualLater", "dualBorrowed"] as const;
const limits = ["clamp", "clampEvent", "clampTiny"] as const;
const limitStops = ["clampScroll", "clampWheel", "clampManual", "clampPixel", "clampFine"] as const;
test.each([...simpleResizes, ...resizeStops, ...dualResizes, ...limits, ...limitStops] as const)(
  "a database between the top line and the restored cursor resizes without parsing (%s)",
  (action) => {
    const clamp = action.startsWith("clamp");
    const shrink = action === "shrink" || clamp;
    const dual = action.startsWith("dual");
    const steps = action === "dualSteps" || action === "dualLater";
    const prefix = "위 문단\n\n".repeat(48);
    const above = prefix + (dual ? "![그림](a.png)\n\n" : "") + "위 문단\n\n".repeat(12);
    const block = '~~~devbox-db\n{"id":"ops"}\n~~~\n\n';
    const pos = above.length + block.length;
    const doc = above + block + "읽던 글\n\n" + "아래 문단\n\n".repeat(clamp ? 3 : 60);
    let heights = 0;
    const measured = EditorView.updateListener.of((update) => {
      if (!update.transactions.length && update.heightChanged) heights++;
    });
    const state = EditorState.create({
      doc,
      selection: { anchor: action === "borrowed" || action === "dualBorrowed" ? pos + 1 : pos },
      extensions: [language, watchComposition, editLayer, measured],
    });
    ensureSyntaxTree(state, doc.length, 5000);
    const view = new EditorView({ parent: document.body, state: state.update({}).state });
    try {
      const { scrollDOM, contentDOM } = view;
      scrollDOM.style.overflowY = "auto";
      contentDOM.style.padding = "0";
      // At fractional zoom clientHeight rounds, while scrollTop can keep the fraction.
      const nudge = action === "clampFine" || action === "clampPixel";
      let height = action === "clampEvent" ? 360.4 : nudge ? 359.6 : 360;
      // CodeMirror measures the actual replacement widget. Only the DOM rectangles are synthetic.
      const first = shrink ? 196 : 28;
      let size = first;
      let extra = 0;
      const textHeight = (state.doc.lines - 3) * 14;
      Object.defineProperties(scrollDOM, {
        clientHeight: { get: () => Math.round(height) },
        clientWidth: { value: 600 },
        scrollHeight: { get: () => (clamp ? textHeight + size : view.contentHeight) },
      });
      if (clamp) {
        // A browser enforces the new bottom as soon as the widget shrinks, before CodeMirror measures it.
        let offset = 0;
        Object.defineProperty(scrollDOM, "scrollTop", {
          get: () => Math.min(offset, scrollDOM.scrollHeight - height),
          set: (y: number) => {
            offset = Math.max(0, Math.min(y, scrollDOM.scrollHeight - height));
          },
        });
      }
      vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
        if (this === scrollDOM) return new DOMRect(0, 0, 600, height);
        if (this === contentDOM) return new DOMRect(0, -scrollDOM.scrollTop, 600, textHeight + size + extra);
        if (this.classList.contains("cm-note-picture")) return new DOMRect(0, 0, 600, 14 + extra);
        return new DOMRect(0, 0, 600, this.classList.contains("cm-note-database") ? size : 14);
      });
      const top = () => view.lineBlockAt(pos).top;
      const letter = () => top() - scrollDOM.scrollTop + 2;
      const coords = view.coordsAtPos.bind(view);
      const reads = vi.spyOn(view, "coordsAtPos").mockImplementation((at, side) => {
        const rect = coords(at, side);
        return at === pos ? new DOMRect(0, letter(), 1, 14) : rect;
      });
      scrollDOM.scrollTop = view.lineBlockAt(above.length).top - (action === "clampTiny" ? 69.6 : 70);
      view.lineBlockAtHeight(0);
      expect(contentDOM.querySelector(".cm-note-database")).not.toBeNull();
      const place = { pos, y: letter() };
      expect(place.y).toBeGreaterThan(70);
      expect(place.y).toBeLessThan(360);
      if (action !== "unplaced") keepPlace(view, place);
      if (action === "scroll" || action === "dualScroll") scrollDOM.scrollTop += 28;
      // The native correction will exactly cancel this scroll, before a scroll event arrives.
      if (action === "dualReturn") scrollDOM.scrollTop -= 50;
      if (action === "wheel" || action === "clampWheel")
        scrollDOM.dispatchEvent(new WheelEvent("wheel", { deltaY: 100, bubbles: true }));
      if (action === "clampManual") {
        scrollDOM.scrollTop = scrollDOM.scrollHeight;
        scrollDOM.dispatchEvent(new Event("scroll"));
      }
      if (action === "selection") view.dispatch({ selection: { anchor: pos } });
      if (action === "edit") view.dispatch({ changes: { from: doc.length, insert: "!" } });
      if (action === "composing") contentDOM.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
      if (action === "jump") view.dispatch({ effects: EditorView.scrollIntoView(pos, { y: "start" }) });
      const before = scrollDOM.scrollTop;
      const blockTop = top();
      const original = view.state;
      heights = 0;
      reads.mockClear();
      if (dual) {
        // The picture is drawn above the first visible line. CodeMirror keeps that line in place.
        expect(contentDOM.querySelector(".cm-note-picture")).not.toBeNull();
        extra = 50;
        expect(view.lineBlockAt(prefix.length).bottom + extra).toBeLessThan(before);
        if (steps) {
          view.requestMeasure();
          view.lineBlockAtHeight(0);
          expect(scrollDOM.scrollTop - before).toBe(extra);
          expect(letter()).toBe(place.y);
          scrollDOM.dispatchEvent(new Event("scroll"));
          if (action === "dualLater") scrollDOM.scrollTop += 28;
        }
      }
      if (action === "viewport") height = 420;
      else size = action === "clampTiny" ? 150 : shrink ? 28 : 308;
      if (clamp) {
        expect(scrollDOM.scrollTop).toBeLessThan(before);
        expect(scrollDOM.scrollTop).toBe(scrollDOM.scrollHeight - height);
        if (action === "clampEvent" || action === "clampScroll" || action === "clampFine")
          scrollDOM.dispatchEvent(new Event("scroll"));
        if (action === "clampScroll") scrollDOM.scrollTop -= 12;
        if (action === "clampPixel") scrollDOM.scrollTop -= 1;
        if (action === "clampFine") scrollDOM.scrollTop -= 0.8;
      }
      const clipped = scrollDOM.scrollTop;
      view.requestMeasure();
      view.lineBlockAtHeight(0);
      const after = scrollDOM.scrollTop;
      expect(view.state).toBe(original);
      expect(heights).toBe(action === "viewport" ? 0 : steps ? 2 : 1);
      if (action === "viewport") expect(reads.mock.calls.some(([at]) => at === pos)).toBe(false);
      expect(top() - blockTop).toBe(size - first + extra);
      // CodeMirror can anchor near the bottom itself. The restoration must not follow the cursor.
      if (nudge) expect(reads.mock.calls.some(([at]) => at === pos)).toBe(false);
      else if (limitStops.some((stop) => action === stop)) expect(after).toBe(clipped);
      else if (action === "grow" || shrink || action === "dual" || action === "dualSteps") {
        expect(after - before).toBe(size - first + extra);
        expect(editorPlace(view)).toEqual(place);
      } else expect(after - before).toBe(extra + (action === "dualLater" ? 28 : 0));
    } finally {
      view.destroy();
    }
  },
);
