import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { ensureSyntaxTree } from "@codemirror/language";
import { EditorState, RangeSet } from "@codemirror/state";
import { drawSelection, EditorView } from "@codemirror/view";
import { afterEach, expect, test, vi } from "vitest";
import { watchComposition } from "../../documents/composition";
import { noteLanguage } from "../markdown/language";
import { blocks, drawnAt } from "./blocks";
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

test.each([
  ["still", 160],
  ["still", 15],
  ["scrolled", 160],
  ["scrolled", 15],
  ["composing", 160],
  ["composing", 15],
] as const)("a late parse above the restored heading while %s (%i lines)", (action, lines) => {
  // Beyond the initial parse, a tall fence becomes one widget. Both viewports are far from the fence.
  const prefix = "앞 문단\n\n".repeat(640);
  const fence = `~~~mermaid\ngraph TD\n${"  A --> B\n".repeat(lines)}~~~\n\n`;
  const above = prefix + fence + "가운데\n\n".repeat(180);
  const doc = above + "## 읽던 제목\n\n" + "아래\n\n".repeat(300);
  const view = new EditorView({
    parent: document.body,
    doc,
    extensions: [language, drawSelection(), watchComposition, editLayer],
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

    if (action === "scrolled") scrollDOM.scrollTop += 900;
    if (action === "composing") contentDOM.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
    const before = scrollDOM.scrollTop;
    ensureSyntaxTree(view.state, doc.length, 5000);
    view.dispatch({});
    // Read the DOM before another frame or any geometry query that would flush the pending measure.
    expect(drawnAt(view.state, prefix.length)).not.toBeNull();
    if (action === "still") {
      expect(contentDOM).toHaveTextContent("읽던 제목");
      expect(Math.abs(top() - scrollDOM.scrollTop)).toBeLessThanOrEqual(1);
    } else expect(scrollDOM.scrollTop).toBe(before);
    expect(view.state.selection.main.head).toBe(0);
  } finally {
    view.destroy();
  }
});
