import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { afterEach, expect, test, vi } from "vitest";
import { watchComposition } from "../documents/composition";
import { caret } from "./editor/caret";
import { noteLanguage } from "./markdown/language";
import { imagePaste, MAX_IMAGE_BYTES, pasteImage } from "./pasteImage";

const PNG = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13];
let view: EditorView | undefined;
afterEach(() => view?.destroy());

function editor(doc: string, cursor: number) {
  view = new EditorView({ state: EditorState.create({ doc, selection: { anchor: cursor } }) });
  return view;
}

test("a pasted PNG is attached once and its markdown lands at the cursor", async () => {
  const v = editor("before  after", 7);
  const attach = vi.fn(async () => ({
    path: "attachments/abc-shot.png",
    markdown: "![shot](attachments/abc-shot.png)",
  }));
  const onError = vi.fn();
  const file = new File([new Uint8Array(PNG)], "shot.png", { type: "image/png" });
  await pasteImage(v, file, { notePath: "a.md", attach, onError });
  expect(attach).toHaveBeenCalledTimes(1);
  expect(attach).toHaveBeenCalledWith({ notePath: "a.md", name: "shot.png", data: btoa(String.fromCharCode(...PNG)) });
  expect(v.state.doc.toString()).toBe("before ![shot](attachments/abc-shot.png) after");
  expect(onError).not.toHaveBeenCalled();
});

test("an image over 2 MiB is refused before any call and the error is shown", async () => {
  const v = editor("text", 4);
  const attach = vi.fn();
  const onError = vi.fn();
  const big = new File([new Uint8Array(MAX_IMAGE_BYTES + 1)], "big.png", { type: "image/png" });
  await pasteImage(v, big, { notePath: "a.md", attach, onError });
  expect(MAX_IMAGE_BYTES).toBe(2 * 1024 * 1024);
  expect(attach).not.toHaveBeenCalled();
  expect(onError).toHaveBeenCalledWith(expect.stringContaining("2 MiB"));
  expect(v.state.doc.toString()).toBe("text");
});

test("a failed attach inserts nothing and reports the error", async () => {
  const v = editor("text", 4);
  const attach = vi.fn(async () => {
    throw new Error("nope");
  });
  const onError = vi.fn();
  await pasteImage(v, new File([new Uint8Array(PNG)], "a.png", { type: "image/png" }), {
    notePath: "a.md",
    attach,
    onError,
  });
  expect(attach).toHaveBeenCalledTimes(1);
  expect(onError).toHaveBeenCalledTimes(1);
  expect(v.state.doc.toString()).toBe("text");
});

test("a paste cannot start attaching when the target is locked while reading the file", async () => {
  const v = editor("before", 0);
  let editable = true;
  const attach = vi.fn(async () => ({ path: "img.png", markdown: "![](img.png)" }));
  const onError = vi.fn();
  const image = new File([new Uint8Array(PNG)], "img.png", { type: "image/png" });
  const pasting = pasteImage(v, image, { notePath: "a.md", attach, onError, stillCurrent: () => editable });
  editable = false;
  await pasting;
  expect(attach).not.toHaveBeenCalled();
  expect(onError).toHaveBeenCalledWith(expect.stringContaining("첨부하지 않았습니다"));
  expect(v.state.doc.toString()).toBe("before");
});

test("the CodeMirror read-only flag blocks a pending paste even without a store lock", async () => {
  const v = editor("before", 0);
  const onError = vi.fn();
  const image = new File([new Uint8Array(PNG)], "img.png", { type: "image/png" });
  await pasteImage(v, image, {
    notePath: "a.md",
    attach: async () => {
      v.setState(EditorState.create({ doc: "before", extensions: [EditorState.readOnly.of(true)] }));
      return { path: "img.png", markdown: "![](img.png)" };
    },
    onError,
  });
  expect(v.state.doc.toString()).toBe("before");
  expect(onError).toHaveBeenCalledWith(expect.stringMatching(/저장.*링크를 넣지 않았습니다/));
});

const picture = "![shot](attachments/abc-shot.png)";
const attached = { path: "attachments/abc-shot.png", markdown: picture };
const png = () => new File([new Uint8Array(PNG)], "shot.png", { type: "image/png" });

/** `¦` marks the cursor, two of them a selection. */
async function pasteAt(marked: string) {
  const [head = "", middle = "", tail] = marked.split("¦");
  const v = editor(head + middle + (tail ?? ""), head.length);
  if (tail !== undefined) v.dispatch({ selection: { anchor: head.length, head: head.length + middle.length } });
  await pasteImage(v, png(), { notePath: "a.md", attach: async () => attached, onError: vi.fn() });
  const { main } = v.state.selection;
  expect(main.empty).toBe(true);
  const text = v.state.doc.toString();
  return `${text.slice(0, main.head)}¦${text.slice(main.head)}`;
}

test.each([
  ["below a fence the cursor is in", "```\nco¦de\n```\n뒤", `\`\`\`\nco¦de\n\`\`\`\n\n${picture}\n\n뒤`],
  ["below a table the cursor is in", "| a |\n| - |\n| ¦1 |\n", `| a |\n| - |\n| ¦1 |\n\n${picture}\n`],
  [
    "below a table from before its first character, where a cell in focus leaves the cursor",
    "글\n\n¦| a |\n| - |\n| 1 |\n",
    `글\n\n¦| a |\n| - |\n| 1 |\n\n${picture}\n`,
  ],
  ["behind the selected text, which stays", "앞 ¦고른 글¦ 뒤", `앞 고른 글${picture}¦ 뒤`],
])("a picture goes %s", async (_, before, after) => {
  expect(await pasteAt(before)).toBe(after);
});

test("a picture goes to the end of a note just opened, and to its start once the cursor was put there", async () => {
  const pasted = async (place: boolean) => {
    // The paste handler brings along what knows of the cursor.
    const state = EditorState.create({ doc: "글\n\n끝", extensions: imagePaste(() => null) });
    const v = new EditorView({ state });
    view = v;
    if (place) v.dispatch({ selection: { anchor: 0 } });
    await pasteImage(v, png(), { notePath: "a.md", attach: async () => attached, onError: vi.fn() });
    return v.state.doc.toString();
  };
  expect(await pasted(false)).toBe(`글\n\n끝\n\n${picture}`);
  expect(await pasted(true)).toBe(`${picture}글\n\n끝`);
});

test("a picture in front of a fence that is never closed gets no more room than it brings", async () => {
  view = new EditorView({ state: EditorState.create({ doc: "```js\n1", extensions: [await noteLanguage(), caret] }) });
  const attach = async () => ({ path: "a.png", markdown: "![](a.png)" });
  const file = new File([new Uint8Array(PNG)], "a.png", { type: "image/png" });
  await pasteImage(view, file, { notePath: "a.md", attach, onError: vi.fn() });
  expect(view.state.doc.toString()).toBe("![](a.png)\n\n```js\n1");
});

test("a picture waits for the end of a composition, and says so when the note is gone by then", async () => {
  const state = () => EditorState.create({ doc: "글", selection: { anchor: 1 }, extensions: [watchComposition] });
  const v = new EditorView({ parent: document.body, state: state() });
  view = v;
  const compose = (type: "compositionstart" | "compositionend") =>
    v.contentDOM.dispatchEvent(new CompositionEvent(type, { bubbles: true }));
  let editable = true;
  const onError = vi.fn();
  const deps = { notePath: "a.md", attach: async () => attached, onError, stillCurrent: () => editable };
  const refused = `이미지는 ${attached.path}에 저장했지만 원래 노트에 링크를 넣지 않았습니다.`;

  compose("compositionstart");
  await pasteImage(v, png(), deps);
  expect(v.state.doc.toString()).toBe("글");
  compose("compositionend");
  await vi.waitFor(() => expect(v.state.doc.toString()).toBe(`글${picture}`));
  expect(onError).not.toHaveBeenCalled();

  compose("compositionstart");
  await pasteImage(v, png(), deps);
  editable = false;
  compose("compositionend");
  await vi.waitFor(() => expect(onError).toHaveBeenCalledWith(refused));
  expect(v.state.doc.toString()).toBe(`글${picture}`);

  editable = true;
  compose("compositionstart");
  await pasteImage(v, png(), deps);
  v.setState(state());
  await vi.waitFor(() => expect(onError).toHaveBeenCalledTimes(2));
  expect(onError).toHaveBeenLastCalledWith(refused);
  expect(v.state.doc.toString()).toBe("글");
});
