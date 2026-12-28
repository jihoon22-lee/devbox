import { ensureSyntaxTree } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
import { EditorView, type WidgetType } from "@codemirror/view";
import { afterEach, expect, test, vi } from "vitest";
import { documentId } from "../../../documents/editorLayer";
import { useDocuments } from "../../../documents/store";
import { createSlot } from "../../database/slot";
import { noteLanguage } from "../../markdown/language";
import { sanitizePreview } from "../../safeHtml";
import { holdNote } from "../../test-wire";
import { blocks } from "../blocks";
import { guard, noteHost } from "../guard";
import { keepPictureSize, pictureSize } from "../pictureSizes";

const language = await noteLanguage();
const line = "![사진](file.png)";
const answer = (alt: string) => sanitizePreview(`<img alt="${alt}" src="data:image/png;base64,AAAA">`);
const views: EditorView[] = [];
afterEach(() => {
  for (const view of views.splice(0)) view.destroy();
  vi.useRealTimers();
  vi.restoreAllMocks();
});
const state = (id: string, render: (text: string) => Promise<DocumentFragment>, doc = line) => {
  const state = EditorState.create({
    doc,
    extensions: [
      language,
      guard,
      documentId.of(id),
      noteHost.of({
        database: createSlot(),
        newDatabase() {},
        source() {},
        docId: () => id,
        render,
        copy() {},
        leave() {},
        follow() {},
        say() {},
        menu() {},
      }),
      blocks,
    ],
  });
  ensureSyntaxTree(state, state.doc.length, 5000);
  return state.update({}).state;
};
function show(next: EditorState) {
  const view = new EditorView({ parent: document.body, state: next });
  views.push(view);
  return view;
}
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((yes) => {
    resolve = yes;
  });
  return { promise, resolve };
}
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

test("a late picture of A is neither shown nor remembered in B", async () => {
  const a = deferred<DocumentFragment>();
  const b = deferred<DocumentFragment>();
  const first = vi.fn(() => a.promise);
  const second = vi.fn(() => b.promise);
  const view = show(state("A", first));
  await settle();
  expect(first).toHaveBeenCalledWith(line, expect.any(AbortSignal));
  view.setState(state("B", second));
  a.resolve(answer("A"));
  await settle();
  expect(view.dom.querySelector("img")).toBeNull();
  expect(second).toHaveBeenCalledOnce();
  b.resolve(answer("B"));
  await settle();
  expect(view.dom.querySelector("img")?.alt).toBe("B");
  view.setState(state("B", second));
  await settle();
  expect(view.dom.querySelector("img")?.alt).toBe("B");
  expect(second).toHaveBeenCalledOnce();
});

test("two copies and a second opening ask only once", async () => {
  const render = vi.fn(async () => answer("한 번"));
  const view = show(state("twice", render, [line, line].join("\n")));
  await settle();
  expect(view.dom.querySelectorAll("img")).toHaveLength(2);
  view.setState(state("twice", render));
  await settle();
  expect(view.dom.querySelector("img")?.alt).toBe("한 번");
  expect(render).toHaveBeenCalledOnce();
});

test("of two hundred pictures only mounted ones ask, at most two at once", async () => {
  const held = deferred<void>();
  const render = vi.fn(async () => {
    await held.promise;
    return answer("그림");
  });
  const doc = Array.from({ length: 200 }, (_, i) => `![${i}](pic.png)`).join("\n\n");
  const view = show(state("many", render, doc));
  await settle();
  const visible = view.dom.querySelectorAll(".cm-note-picture").length;
  expect(visible).toBeLessThan(200);
  expect(render).toHaveBeenCalledTimes(2);
  view.setState(state("other", render, "글"));
  held.resolve();
  await settle();
  expect(render).toHaveBeenCalledTimes(2);
  view.setState(state("many", render, doc));
  await settle();
  expect(render.mock.calls.length).toBeLessThanOrEqual(visible + 2);
  expect(view.dom.querySelectorAll("img")).toHaveLength(visible);
});

test("neither a refused request nor a missing image is kept", async () => {
  const render = vi.fn(async () => answer("다시"));
  render.mockRejectedValueOnce(new Error("unavailable"));
  render.mockResolvedValueOnce(sanitizePreview('<span class="md-image-missing">없음</span>'));
  const view = show(state("again", render));
  await settle();
  expect(view.dom.querySelector(".cm-note-picture")?.textContent).toContain(line);
  view.setState(state("again", render));
  await settle();
  expect(view.dom.querySelector(".md-image-missing")?.textContent).toBe("없음");
  view.setState(state("again", render));
  await settle();
  expect(view.dom.querySelector("img")?.alt).toBe("다시");
  expect(render).toHaveBeenCalledTimes(3);
});

test("estimating repeated picture blocks reads current sizes without serializing a key per block", () => {
  const id = "estimates";
  const note = state(id, async () => answer("unused"), [line, line, "![둘](missing.png)"].join("\n\n"));
  const widgets: WidgetType[] = [];
  for (const set of note.facet(EditorView.decorations)) {
    if (typeof set === "function") continue;
    set.between(0, note.doc.length, (_from, _to, { spec }) => {
      if (spec.block && spec.widget) widgets.push(spec.widget);
    });
  }
  expect(widgets).toHaveLength(3);
  const measure = () => {
    const stringify = vi.spyOn(JSON, "stringify");
    try {
      const heights = widgets.map((widget) => widget.estimatedHeight);
      return { heights, serializations: stringify.mock.calls.length };
    } finally {
      stringify.mockRestore();
    }
  };
  keepPictureSize("other-note", "file.png", { width: 32, height: 7 });
  expect(measure()).toEqual({ heights: [-1, -1, -1], serializations: 0 });
  keepPictureSize(id, "file.png", { width: 32, height: 19 });
  expect(measure()).toEqual({ heights: [19, 19, -1], serializations: 0 });
  keepPictureSize(id, "file.png", { width: 32, height: 27 });
  expect(measure()).toEqual({ heights: [27, 27, -1], serializations: 0 });
});

test("the last 500 sizes are keyed by document and address, including a recent read", () => {
  for (let i = 0; i < 500; i++) keepPictureSize("sizes", String(i), { width: 100, height: i + 1 });
  expect(pictureSize("sizes", "0")).toEqual({ width: 100, height: 1 });
  keepPictureSize("elsewhere", "0", { width: 1, height: 2 });
  expect(pictureSize("sizes", "0")?.height).toBe(1);
  expect(pictureSize("sizes", "1")).toBeUndefined();
  expect(pictureSize("elsewhere", "0")?.height).toBe(2);
  // Replacing the oldest entry renews it without consuming a second slot.
  keepPictureSize("sizes", "2", { width: 16, height: 9 });
  keepPictureSize("elsewhere", "1", { width: 8, height: 6 });
  expect(pictureSize("sizes", "2")?.height).toBe(9);
  expect(pictureSize("sizes", "3")).toBeUndefined();
  expect(pictureSize("sizes", "4")?.height).toBe(5);
  expect(pictureSize("elsewhere", "1")?.height).toBe(6);
});

test("closing a session forgets the picture bytes", async () => {
  const render = vi.fn(async () => answer("attachment"));
  holdNote("close.md", line);
  const view = show(state("close.md", render));
  await settle();
  useDocuments.setState({ docs: {} });
  holdNote("close.md", line);
  view.setState(state("close.md", render));
  await settle();
  expect(render).toHaveBeenCalledTimes(2);
  useDocuments.setState({ docs: {} });
});

test("the 32 MiB byte cache evicts the older picture after a recent hit", async () => {
  // Control serialized cost without constructing or decoding large images.
  const html = vi.spyOn(Element.prototype, "outerHTML", "get").mockReturnValue("x".repeat(6 * 1024 * 1024));
  const render = vi.fn(async (_: string) => answer("cached"));
  const open = (name: string) => state("budget", render, "![" + name + "](file.png)");
  const view = show(open("A"));
  await settle();
  for (const name of ["B", "A", "C", "A", "B"]) {
    view.setState(open(name));
    await settle();
  }
  expect(render.mock.calls.map(([line]) => line)).toEqual(
    ["A", "B", "C", "B"].map((name) => "![" + name + "](file.png)"),
  );
  expect(html).toHaveBeenCalled();
});

test("closing a note aborts the two active pictures and drops its queue immediately", async () => {
  holdNote("closing.md", line);
  const pending = deferred<DocumentFragment>();
  const signals: AbortSignal[] = [];
  const render = vi.fn((_: string, signal?: AbortSignal) => {
    if (signal) signals.push(signal);
    return pending.promise;
  });
  const view = show(state("closing.md", render, line + "\n\n![둘](b)\n\n![셋](c)"));
  await settle();
  useDocuments.setState({ docs: {} });
  view.setState(state("after", async () => answer("new")));
  await settle();
  pending.resolve(answer("late"));
  expect(signals.map((signal) => signal.aborted)).toEqual([true, true]);
  expect(render).toHaveBeenCalledTimes(2);
  expect(view.dom.querySelector("img")?.alt).toBe("new");
});

test("two stalled pictures release both slots just once, ignore late replies and allow retry", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const a = deferred<DocumentFragment>();
  const b = deferred<DocumentFragment>();
  const render = vi.fn(() => a.promise);
  const other = vi.fn(async () => (await b.promise).cloneNode(true) as DocumentFragment);
  const doc = [line, "![둘](b)", "![셋](c)"].join("\n\n");
  const view = show(state("slow", render, doc));
  await vi.advanceTimersByTimeAsync(0);
  expect(render).toHaveBeenCalledTimes(2);
  view.setState(state("next", other, doc));
  await vi.advanceTimersByTimeAsync(9999);
  expect(other).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(1);
  expect(other).toHaveBeenCalledTimes(2);
  a.resolve(answer("expired"));
  await vi.advanceTimersByTimeAsync(0);
  expect(other).toHaveBeenCalledTimes(2);
  b.resolve(answer("next"));
  await vi.advanceTimersByTimeAsync(0);
  expect(view.dom.querySelectorAll("img[alt=next]")).toHaveLength(3);
  const retry = vi.fn(() => new Promise<DocumentFragment>(() => {})).mockResolvedValueOnce(answer("fresh"));
  view.setState(state("slow", retry, doc));
  await vi.advanceTimersByTimeAsync(10000);
  expect(retry).toHaveBeenCalledTimes(3);
  expect(view.dom.querySelector("img")?.alt).toBe("fresh");
  const button = view.dom.querySelector<HTMLButtonElement>(".cm-note-picture button")!;
  expect(button.textContent).toBe("다시 시도");
  expect(button.parentElement?.textContent).toContain("![둘](b)");
  retry.mockResolvedValueOnce(answer("retried"));
  const selection = view.state.selection;
  button.click();
  await vi.advanceTimersByTimeAsync(0);
  expect(view.state.selection).toBe(selection);
  expect(view.dom.querySelector("img[alt=retried]")).not.toBeNull();
});
