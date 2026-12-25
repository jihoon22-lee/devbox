import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { expect, test, vi } from "vitest";
import { noteLanguage } from "../markdown/language";
import { blocks, drawnAt } from "./blocks";
import { DatabaseBox } from "./drawn/database";

const render = vi.hoisted(() =>
  vi.fn(async (source: string) => {
    const svg = document.createDocumentFragment();
    svg.append(source);
    return { svg };
  }),
);
vi.mock("../diagram", () => ({ drawDiagram: render }));

const language = await noteLanguage();
const stateOf = (doc: string) => EditorState.create({ doc, extensions: [language, blocks] });

function widgets(state: EditorState) {
  const result = [];
  for (const set of state.facet(EditorView.decorations)) {
    if (typeof set === "function") continue;
    for (const at = set.iter(); at.value; at.next()) {
      const widget = at.value.spec.widget;
      if (widget) result.push({ widget, line: state.doc.lineAt(at.from).number, replaces: at.from < at.to });
    }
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

test("a database reads a JSON id only, opens as source, and mermaid takes no other words", () => {
  const state = stateOf(
    '~~~devbox-db more\n{"id":"ops"}\n~~~\n~~~devbox-db\nid: ops\n~~~\n~~~mermaid more\nhello\n~~~',
  );
  const boxes = widgets(state);
  expect(boxes.map(({ widget }) => (widget instanceof DatabaseBox ? widget.id : widget.constructor.name))).toEqual([
    "ops",
    null,
    "Copy",
  ]);
  expect(drawnAt(state.update({ selection: { anchor: 2 } }).state, 2)).toBeNull();
});

test("a diagram keeps its element, waits for the last edit, and drops a late answer", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const state = stateOf("앞\n\n~~~mermaid\ngraph TD; A-->B\n~~~\n");
  const view = new EditorView({ parent: document.body, state });
  try {
    const painted = () => view.dom.querySelector(".cm-note-diagram")!;
    const first = painted();
    await vi.advanceTimersByTimeAsync(0);
    expect(first.textContent).toBe("graph TD; A-->B");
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
    expect(painted().textContent).toContain("A-->B");
    expect(painted()).toBe(first);
    expect(render).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(1);
    expect(first.textContent).toBe("graph TD; A-->B12");
    view.setState(state);
    expect(painted().textContent).toBe("graph TD; A-->B");
    expect(render).toHaveBeenCalledTimes(3);
  } finally {
    view.destroy();
    vi.useRealTimers();
  }
});
