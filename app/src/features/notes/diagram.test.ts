import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { render as mount } from "@testing-library/react";
import { createElement } from "react";
import { expect, test, vi } from "vitest";
import { drawDiagram } from "./diagram";
import { blocks } from "./editor/blocks";
import { noteLanguage } from "./markdown/language";
import { NETWORK_BLOCKED } from "./mermaidPolicy";
import { RenderedPreview } from "./RenderedPreview";

const render = vi.hoisted(() => vi.fn(async () => ({ svg: "<svg><script>bad</script><text>그림</text></svg>" })));
// The public queue waits for the previous call. Its underlying renderer is still usable.
const recovery = vi.hoisted(() => vi.fn(async () => ({ svg: "<svg><text>다음</text></svg>" })));
vi.mock("mermaid", () => ({ default: { initialize() {}, render, mermaidAPI: { render: recovery } } }));

test("a blocked kind never reaches Mermaid", async () => {
  expect(await drawDiagram("pie\n title No")).toEqual({ refused: NETWORK_BLOCKED });
  expect(render).not.toHaveBeenCalled();
});
test("bad syntax gives one line", async () => {
  render.mockRejectedValueOnce(new Error("syntax"));
  expect(await drawDiagram("graph TD; A[")).toEqual({
    refused: "다이어그램을 그리지 못했습니다. 문법을 확인해 주세요.",
  });
});
test("a good diagram gives only the clean drawing", async () => {
  const result = await drawDiagram("graph TD; A-->B");
  expect("svg" in result && result.svg.querySelector("svg")?.textContent).toBe("그림");
});

test("a stalled reader block expires, removes its board and lets the next block render", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  let late!: (value: { svg: string }) => void;
  render.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        late = resolve;
      }),
  );
  const source = "graph TD; A-->slow";
  const result = {
    html: '<div class="mermaid-block" data-idx="0"></div><div class="mermaid-block" data-idx="1"></div>',
    mermaid: [source, "graph TD; B-->C"],
  };
  const view = mount(createElement(RenderedPreview, { result }));
  try {
    const count = document.body.childElementCount;
    const [first, second] = view.container.querySelectorAll(".mermaid-block");
    await vi.advanceTimersByTimeAsync(9999);
    expect(document.body.childElementCount).toBe(count + 1);
    await vi.advanceTimersByTimeAsync(1);
    expect(document.body.childElementCount).toBe(count);
    expect(first?.querySelector("pre")?.textContent).toBe(source);
    expect(recovery).toHaveBeenCalledOnce();
    expect(second?.querySelector("svg")?.textContent).toBe("다음");
    late({ svg: "<svg><text>late</text></svg>" });
    await vi.advanceTimersByTimeAsync(0);
    expect(first?.querySelector("svg")).toBeNull();
  } finally {
    view.unmount();
    vi.useRealTimers();
  }
});

test("a locked diagram shows inert source on first failure and on timeout, retaining its last drawing", async () => {
  const language = await noteLanguage();
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const unsafe = "graph TD; A[<img src=x>]";
  const view = new EditorView({
    parent: document.body,
    state: EditorState.create({
      doc: "~~~mermaid\n" + unsafe + "\n~~~\n",
      extensions: [language, blocks, EditorState.readOnly.of(true)],
    }),
  });
  try {
    const source = () => view.dom.querySelector(".cm-note-reason + pre");
    const diagram = () => view.dom.querySelector(".cm-note-diagram")!;
    const edit = (insert: string) => {
      const { from, to } = view.state.doc.line(2);
      view.dispatch({ changes: { from, to, insert } });
    };
    await vi.advanceTimersByTimeAsync(0);
    expect(source()?.textContent).toBe(unsafe);
    expect(diagram().querySelector("img")).toBeNull();
    edit("graph TD; B-->C");
    await vi.advanceTimersByTimeAsync(300);
    expect(source()).toBeNull();
    const previous = diagram().firstElementChild;
    expect(previous?.shadowRoot?.querySelector("svg")?.textContent).toBe("그림");
    let late!: (value: { svg: string }) => void;
    render.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          late = resolve;
        }),
    );
    edit("graph TD; A-->slow");
    await vi.advanceTimersByTimeAsync(10300);
    expect(source()?.textContent).toBe("graph TD; A-->slow");
    expect(diagram().firstElementChild).toBe(previous);
    late({ svg: "<svg><text>late</text></svg>" });
    await vi.advanceTimersByTimeAsync(0);
    expect(diagram().firstElementChild).toBe(previous);
    edit("graph TD; B-->C");
    await vi.advanceTimersByTimeAsync(300);
    edit("graph TD; A-->slow");
    await vi.advanceTimersByTimeAsync(300);
    expect(source()).toBeNull();
    expect(diagram().firstElementChild).not.toBe(previous);
  } finally {
    view.destroy();
    vi.useRealTimers();
  }
});
