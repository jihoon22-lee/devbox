import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { afterEach, expect, test, vi } from "vitest";
import { documentId } from "../../../documents/editorLayer";
import { useDocuments } from "../../../documents/store";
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
});
const state = (id: string, render: (text: string) => Promise<DocumentFragment>, doc = line) =>
  EditorState.create({
    doc,
    extensions: [
      language,
      guard,
      documentId.of(id),
      noteHost.of({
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
  expect(first).toHaveBeenCalledWith(line);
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
  expect(view.dom.querySelector(".cm-note-picture")?.textContent).toBe(line);
  view.setState(state("again", render));
  await settle();
  expect(view.dom.querySelector(".md-image-missing")?.textContent).toBe("없음");
  view.setState(state("again", render));
  await settle();
  expect(view.dom.querySelector("img")?.alt).toBe("다시");
  expect(render).toHaveBeenCalledTimes(3);
});

test("the last 500 sizes are keyed by document and address, including a recent read", () => {
  for (let i = 0; i < 500; i++) keepPictureSize("sizes", String(i), { width: 100, height: i + 1 });
  expect(pictureSize("sizes", "0")).toEqual({ width: 100, height: 1 });
  keepPictureSize("elsewhere", "0", { width: 1, height: 2 });
  expect(pictureSize("sizes", "0")?.height).toBe(1);
  expect(pictureSize("sizes", "1")).toBeUndefined();
  expect(pictureSize("elsewhere", "0")?.height).toBe(2);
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
