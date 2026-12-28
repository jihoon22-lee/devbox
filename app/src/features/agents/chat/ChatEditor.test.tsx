import { act, cleanup, createEvent, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { createRef } from "react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { setEnterSends } from "../../settings/preferences";
import { useDraftCopies } from "../detail/draftCopies";
import { DRAFT_KEY, stored } from "../detail/draftStorage";
import { appendLast, composingDrafts, draftOf, stampOf, takeSent, useDrafts } from "../detail/drafts";
import { writing } from "../detail/writing";
import { chatTask } from "../test-fixtures";
import { ChatEditor, type ChatEditorHandle } from "./ChatEditor";
import { ChatTab } from "./ChatTab";
import { boxText, chatEditor, composeText, openFeed, pasteText, pressKey, sizedList, typeText } from "./testing";

const drawn = vi.hoisted(() => ({ list: 0 }));
vi.mock("./ChatList", async (original) => {
  const actual = await original<typeof import("./ChatList")>();
  return {
    ...actual,
    ChatList(props: Parameters<typeof actual.ChatList>[0]) {
      drawn.list += 1;
      return actual.ChatList(props);
    },
  };
});

beforeEach(() => {
  localStorage.clear();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
});
afterEach(() => {
  cleanup();
  setEnterSends(false);
});

function mount(commands: string[] = [], focusRequest?: number) {
  const onSubmit = vi.fn();
  const handle = createRef<ChatEditorHandle>();
  const node = (commands: string[], focusRequest?: number) => (
    <ChatEditor
      ref={handle}
      key="a"
      task="a"
      placeholder="다음 지시를 쓰세요."
      commands={commands}
      focusRequest={focusRequest}
      onSubmit={onSubmit}
    />
  );
  const view = render(node(commands, focusRequest));
  return {
    onSubmit,
    view,
    handle,
    box: () => chatEditor().contentDOM,
    show: (commands: string[], focusRequest?: number) => view.rerender(node(commands, focusRequest)),
  };
}
/** As a returned instruction, a quote or a failure log comes in. */
const append = (text: string) =>
  act(() => useDrafts.getState().set("a", appendLast(useDrafts.getState().text.a ?? "", text)));
const settled = () => act(() => new Promise<void>((done) => setTimeout(done, 20)));
const cursor = () => chatEditor().state.selection.main.head;
const count = (text: string, part: string) => text.split(part).length - 1;

test("it is a text box with a name", () => {
  const { box } = mount();
  expect(screen.getByRole("textbox", { name: "에이전트에게 보낼 지시" })).toBe(box());
  expect(box()).toHaveAttribute("aria-multiline", "true");
  expect(box()).toHaveAttribute("aria-placeholder", "다음 지시를 쓰세요.");
  // The app's keys are heard as in a text box.
  expect(box().closest("[data-keyscope]")).toBeNull();
});

test("Enter breaks the line and Ctrl+Enter sends once", () => {
  const { onSubmit, handle } = mount();
  typeText("하나");
  pressKey({ key: "Enter" });
  typeText("  둘");
  pressKey({ key: "Enter", shiftKey: true });
  expect(boxText()).toBe("하나\n  둘\n");
  expect(onSubmit).not.toHaveBeenCalled();
  pressKey({ key: "Enter", ctrlKey: true });
  expect(onSubmit).toHaveBeenCalledTimes(1);
  expect(boxText()).toBe("하나\n  둘\n");
  act(() => handle.current!.submit());
  expect(onSubmit).toHaveBeenCalledTimes(2);
});

test("with the setting on Enter sends, and one that was held before does nothing", () => {
  setEnterSends(true);
  const { onSubmit, box } = mount();
  typeText("하나");
  fireEvent.keyDown(box(), { key: "Enter", repeat: true });
  expect(onSubmit).not.toHaveBeenCalled();
  fireEvent.keyUp(box(), { key: "Enter" });
  pressKey({ key: "Enter" });
  expect(onSubmit).toHaveBeenCalledTimes(1);
  expect(boxText()).toBe("하나");
});

test("every change is in the draft at once, with its version", () => {
  mount(["review"]);
  typeText("/review a");
  expect(draftOf("a")).toEqual({ text: "/review a", command: "review", origin: "typed", version: 1 });
  pressKey({ key: "z", ctrlKey: true });
  expect(draftOf("a")).toEqual({ text: "", command: undefined, origin: "typed", version: 2 });
  pressKey({ key: "y", ctrlKey: true });
  expect(draftOf("a")).toEqual({ text: "/review a", command: "review", origin: "typed", version: 3 });
});

test("an_outside_text_comes_in", () => {
  mount();
  typeText("먼저 쓴 글");
  act(() => chatEditor().dispatch({ selection: { anchor: 0 } }));
  append("되돌린 글");
  expect(boxText()).toBe("먼저 쓴 글\n\n되돌린 글");
  expect(cursor()).toBe(boxText().length);
  // The editor writes back nothing of it.
  expect(draftOf("a").version).toBe(2);
  pressKey({ key: "z", ctrlKey: true });
  expect(boxText()).toBe("먼저 쓴 글");
  expect(draftOf("a").text).toBe("먼저 쓴 글");
});

test("a text from outside with line breaks of Windows comes in as well", () => {
  mount();
  append("로그\r\n50%\r100%");
  expect(boxText()).toBe("로그\n50%\n100%");
  expect(cursor()).toBe(boxText().length);
});

test("an editor opens with the draft and its mark, the cursor at the end", () => {
  act(() => useDrafts.getState().write("a", "/review a", { name: "review", origin: "typed" }));
  mount();
  expect(boxText()).toBe("/review a");
  expect(cursor()).toBe(9);
  // Also before the tool has told of its commands.
  expect(screen.getByRole("status")).toHaveTextContent("명령으로 보냅니다: /review");
  expect(screen.getByText("/review", { selector: ".cm-command" })).toBeInTheDocument();
  expect(draftOf("a").version).toBe(1);
});

test("a list that comes late marks the name that was typed before", () => {
  const { show } = mount();
  typeText("/review ");
  expect(screen.queryByRole("status")).not.toBeInTheDocument();
  show(["review"]);
  expect(screen.getByRole("status")).toHaveTextContent("명령으로 보냅니다: /review");
  expect(draftOf("a").command).toBe("review");
});

test("paths are marked wherever they are, addresses are not", () => {
  mount();
  pasteText('@src/main.rs a@b.com\n읽어 줘 (@docs/a.md @"내 메모.md" 뒤 [@b {@c');
  const marked = [...document.querySelectorAll(".cm-path")].map((path) => path.textContent);
  expect(marked).toEqual(["@src/main.rs", "@docs/a.md", '@"내 메모.md"', "@b", "@c"]);
});

test("a character that is not seen is written out, and goes as it is", () => {
  mount();
  pasteText("a\u202eb\u202a\tc\nd");
  const marks = [...document.querySelectorAll(".cm-specialChar")];
  expect(marks.map((mark) => mark.textContent)).toEqual(["\\u{202e}", "\\u{202a}"]);
  expect(marks[0]).toHaveAttribute("aria-label", "보이지 않는 문자 \\u{202e}");
  expect(boxText()).toBe("a\u202eb\u202a\tc\nd");
  expect(draftOf("a").text).toBe("a\u202eb\u202a\tc\nd");
});

const marks = () => [...document.querySelectorAll(".cm-specialChar")].map((mark) => mark.textContent);
const marked = (code: string) => `\\u{${code}}`;

test.each<[string, string, string[]]>([
  ["a tag character", "a\u{e0041}b", ["e0041"]],
  ["a tag that has no character", "a\u{e0002}b", ["e0002"]],
  ["joiners of words", "a\u2060b\u2063c\u180ed", ["2060", "2063", "180e"]],
  ["joiners between Latin letters", "a\u200db\u200cc", ["200d", "200c"]],
  ["joiners in a row", "👨\u200d\u200d👩", ["200d", "200d"]],
  ["a joiner at an end", "👨\u200d", ["200d"]],
  ["selectors with nothing to select", "a\ufe0f \u{e0100}❤\ufe0f\ufe0f", ["fe0f", "e0100", "fe0f"]],
  ["a flag of tags", "🏴\u{e0067}\u{e007f}", ["e0067", "e007f"]],
  [
    "Hangul fillers and the grapheme joiner",
    "a\u115f\u1160\u3164\uffa0\u034fb",
    ["115f", "1160", "3164", "ffa0", "34f"],
  ],
  ["Hangul syllables and letters", "한 ㄱ \u1112\u1161\u11ab", []],
  ["a family", "👨\u200d👩\u200d👧", []],
  ["pictures with a selector or a tone", "🏳\ufe0f\u200d🌈 👩🏽\u200d💻 1\ufe0f\u20e3 葛\u{e0100}", []],
  ["letters that join", "می\u200cخواهم क्\u200dष", []],
  ["a line feed and a tab", "a\n\tb", []],
])("not seen: %s", (_name, text, codes) => {
  mount();
  pasteText(text);
  expect(marks()).toEqual(codes.map(marked));
  expect(boxText()).toBe(text);
});

test("a joiner that loses its neighbour is marked then, and not while it has both", () => {
  mount();
  pasteText("👨\u200d");
  expect(marks()).toEqual([marked("200d")]);
  typeText("👩");
  expect(marks()).toEqual([]);
  act(() => chatEditor().dispatch({ changes: { from: 3, to: 5 }, userEvent: "delete.forward" }));
  expect(marks()).toEqual([marked("200d")]);
});

test("a long run of characters that are not seen leaves the box writable", () => {
  mount();
  pasteText("\u{e0041}".repeat(2000));
  expect(marks().length).toBeGreaterThan(0);
  typeText("끝");
  expect(boxText().endsWith("끝")).toBe(true);
});

describe("a_text_that_comes_in_during_a_composition_is_kept", () => {
  test.each<[string, string, () => void]>([
    ["behind the text", "먼저 ", () => composeText("하")],
    ["with nothing composed yet in an empty draft", "", () => {}],
    ["in an empty draft", "", () => composeText("하")],
    ["behind line breaks", "먼저\n\n\n", () => {}],
    ["with only line breaks written", "\n\n", () => {}],
  ])("%s", async (_name, before, compose) => {
    const { onSubmit, box } = mount();
    if (before) typeText(before);
    fireEvent.compositionStart(box());
    compose();
    const over = boxText().length - before.length;
    append("되돌린 글");
    append("또 하나");
    // Not into the composition.
    expect(boxText()).not.toContain("되돌린 글");
    composeText("한", over);
    fireEvent.keyDown(box(), { key: "Enter", ctrlKey: true, isComposing: true });
    const kept = draftOf("a").text;
    fireEvent.compositionEnd(box());
    await settled();
    expect(boxText()).toBe(draftOf("a").text);
    for (const text of [kept, boxText()])
      expect([text.startsWith(`${before}한\n`), count(text, "되돌린 글"), count(text, "또 하나")]).toEqual([
        true,
        1,
        1,
      ]);
    // The user has not seen those texts when the key was pressed.
    expect(onSubmit).not.toHaveBeenCalled();
    fireEvent.keyUp(box(), { key: "Enter", ctrlKey: true });
    pressKey({ key: "Enter", ctrlKey: true });
    expect(onSubmit).toHaveBeenCalledTimes(1);
  });

  test("also when the editor goes away in between", async () => {
    const { box, view } = mount();
    fireEvent.compositionStart(box());
    composeText("하");
    append("되돌린 글");
    composeText("한", 1);
    view.unmount();
    await settled();
    expect(draftOf("a").text).toBe("한\n\n되돌린 글");
  });

  test("the next syllable waits for it no more than the first", async () => {
    const { box } = mount();
    fireEvent.compositionStart(box());
    composeText("하");
    append("되돌린 글");
    fireEvent.compositionEnd(box());
    fireEvent.compositionStart(box());
    composeText("ㄴ");
    await settled();
    expect(boxText()).toBe("하ㄴ");
    expect(draftOf("a").text).toBe("하ㄴ\n\n되돌린 글");
    composeText("나", 1);
    fireEvent.compositionEnd(box());
    await settled();
    expect(boxText()).toBe("하나\n\n되돌린 글");
    // The user writes on where they were.
    expect(cursor()).toBe(2);
  });

  test("a command that comes behind a cancelled composition is no command of the user's", async () => {
    const { box } = mount(["usage"]);
    fireEvent.compositionStart(box());
    composeText("ㅎ");
    append("/usage 12%");
    composeText("", 1);
    fireEvent.compositionEnd(box());
    await settled();
    expect(boxText().trim()).toBe("/usage 12%");
    expect(draftOf("a").command).toBeUndefined();
  });
});

test.each(["elsewhere", "here", "during", "later"])(
  "cancelling input cannot revive a confirmed submission (%s)",
  async (when) => {
    const { box } = mount();
    typeText("이미 보낸 글");
    const first = draftOf("a");
    const stamp = stampOf("a");
    const key = "devbox.agentDrafts";
    fireEvent.compositionStart(box());
    if (when === "during") composeText("ㅎ");
    if (when === "elsewhere") {
      const oldValue = localStorage.getItem(key);
      const newValue = JSON.stringify({ state: { text: {}, marks: {} }, version: 0 });
      localStorage.setItem(key, newValue);
      act(() => void dispatchEvent(new StorageEvent("storage", { key, oldValue, newValue })));
    } else if (when !== "later") {
      await act(async () => {
        await writing(() => takeSent("a", first.text, first.version, stamp));
      });
    }
    expect(boxText()).toBe(first.text + (when === "during" ? "ㅎ" : ""));
    if (when !== "during") composeText("ㅎ");
    composeText("", 1);
    fireEvent.compositionEnd(box());
    await settled();
    if (when === "later") {
      await act(async () => {
        await writing(() => takeSent("a", first.text, first.version, stamp));
      });
    }
    expect(JSON.parse(localStorage.getItem(key)!).state.text.a).toBeUndefined();
    expect([boxText(), draftOf("a").text]).toEqual(["", ""]);
    expect(composingDrafts.has("a")).toBe(false);
  },
);

test.each(["", "저장된 글 "])(
  "a cancelled composition keeps unsaved input after %s when storage is full",
  async (base) => {
    const { box } = mount();
    if (base) typeText(base);
    const original = Storage.prototype.setItem;
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
      if (key === "devbox.agentDrafts") throw new Error("quota");
      original.call(this, key, value);
    });
    typeText("아직 저장되지 않은 글");
    fireEvent.compositionStart(box());
    composeText("ㅎ");
    composeText("", 1);
    fireEvent.compositionEnd(box());
    await settled();
    expect(boxText()).toBe(base + "아직 저장되지 않은 글");
  },
);

test("a new letter after the reply remains visible and survives closing mid-composition", async () => {
  const { box, view } = mount();
  typeText("보낸 글");
  const first = draftOf("a");
  const stamp = stampOf("a");
  fireEvent.compositionStart(box());
  await act(async () => {
    await writing(() => takeSent("a", first.text, first.version, stamp));
  });
  composeText("한");
  view.unmount();
  await settled();
  expect(JSON.parse(localStorage.getItem("devbox.agentDrafts")!).state.text.a).toBe("보낸 글한");
  expect(composingDrafts.has("a")).toBe(false);
});

test.each([false, true])(
  "an append from a second window survives final input before or after it (%s)",
  async (done) => {
    const { box } = mount();
    typeText("앞 ");
    fireEvent.compositionStart(box());
    composeText(done ? "한" : "ㅎ");
    const key = "devbox.agentDrafts";
    const oldValue = localStorage.getItem(key);
    const saved = JSON.parse(oldValue!);
    saved.state.text.a += "\n외부 로그";
    saved.state.stamps.a = crypto.randomUUID();
    delete saved.state.inputs;
    const newValue = JSON.stringify(saved);
    localStorage.setItem(key, newValue);
    act(() => void dispatchEvent(new StorageEvent("storage", { key, oldValue, newValue })));
    if (!done) composeText("한", 1);
    fireEvent.compositionEnd(box());
    await settled();
    expect(boxText()).toBe("앞 한\n외부 로그");
    typeText("더");
    expect(boxText()).toContain("외부 로그");
    expect(JSON.parse(localStorage.getItem(key)!).state.text.a).toBe(boxText());
  },
);

test.each(["append", "appendOnce"] as const)(
  "%s during composition keeps a concurrent replacement separate from the log",
  async (method) => {
    const { box } = mount();
    typeText("앞 ");
    fireEvent.compositionStart(box());
    composeText("ㅎ");
    const state = { text: { a: "다른 창" }, marks: {}, stamps: { a: crypto.randomUUID() } };
    localStorage.setItem(DRAFT_KEY, JSON.stringify({ state, version: 0 }));
    act(() => useDrafts.getState()[method]("a", "로그"));
    composeText("한", 1);
    fireEvent.compositionEnd(box());
    await settled();
    expect([boxText(), stored()?.text.a]).toEqual(["앞 한\n로그", "앞 한\n로그"]);
    expect(stored()?.copies?.a).toMatchObject([{ text: "다른 창" }]);
  },
);

test.each(["during", "after", "cancel", "quota"])(
  "a peer replaces the whole draft during composition (%s)",
  async (phase) => {
    const { box } = mount();
    typeText("앞 ");
    fireEvent.compositionStart(box());
    composeText("ㅎ");
    if (phase === "after") composeText("한", 1);
    const other = "다른 창에서 새로 쓴 글";
    const oldValue = localStorage.getItem(DRAFT_KEY);
    const state = { text: { a: other }, marks: {}, stamps: { a: crypto.randomUUID() } };
    const newValue = JSON.stringify({ state, version: 0 });
    localStorage.setItem(DRAFT_KEY, newValue);
    act(() => void dispatchEvent(new StorageEvent("storage", { key: DRAFT_KEY, oldValue, newValue })));
    if (phase === "quota")
      vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
        throw new Error("quota");
      });
    if (phase !== "after") composeText(phase === "cancel" ? "" : "한", 1);
    fireEvent.compositionEnd(box());
    await settled();
    if (phase === "cancel") {
      expect([boxText(), stored()?.text.a]).toEqual([other, other]);
      expect(stored()?.copies?.a).toBeUndefined();
    } else if (phase === "quota") {
      expect(boxText()).toBe("앞 한");
      expect(useDraftCopies.getState().failed.a).toBe(true);
      expect(stored()?.text.a).toBe(other);
    } else {
      expect([boxText(), stored()?.text.a]).toEqual(["앞 한", "앞 한"]);
      expect(stored()?.copies?.a).toMatchObject([{ text: other }]);
    }
  },
);

test.each([true, false])("a cancelled second syllable keeps the first, saved before the lock %s", async (saved) => {
  const { box } = mount();
  typeText("앞 ");
  fireEvent.compositionStart(box());
  composeText("ㅎ");
  if (saved) composeText("한", 1);
  const other = "다른 창";
  const state = { text: { a: other }, stamps: { a: crypto.randomUUID() }, marks: {} };
  await act(async () => {
    await navigator.locks.request(DRAFT_KEY, async () => {
      localStorage.setItem(DRAFT_KEY, JSON.stringify({ state, version: 0 }));
      if (!saved) composeText("한", 1);
      fireEvent.compositionEnd(box());
      fireEvent.compositionStart(box());
      composeText("ㄴ");
      composeText("", 1);
      fireEvent.compositionEnd(box());
      await new Promise((ok) => setTimeout(ok, 5));
    });
    await navigator.locks.request(DRAFT_KEY, () => {});
  });
  await settled();
  expect([boxText(), stored()?.text.a]).toEqual(["앞 한", "앞 한"]);
  expect(stored()?.copies?.a).toMatchObject([{ text: other }]);
});

test.each(["", "새 초안"])("a peer consumes the final Korean letter then writes %s", async (replacement) => {
  const { box } = mount();
  typeText("앞 ");
  fireEvent.compositionStart(box());
  composeText("한");
  const oldValue = localStorage.getItem(DRAFT_KEY);
  expect(stored()?.text.a).toBe("앞 한");
  const newValue = JSON.stringify({ state: { text: {}, marks: {} }, version: 0 });
  localStorage.setItem(DRAFT_KEY, newValue);
  act(() => void dispatchEvent(new StorageEvent("storage", { key: DRAFT_KEY, oldValue, newValue })));
  if (replacement) {
    const next = JSON.stringify({ state: { text: { a: replacement }, marks: {}, stamps: { a: crypto.randomUUID() } } });
    localStorage.setItem(DRAFT_KEY, next);
    act(() => void dispatchEvent(new StorageEvent("storage", { key: DRAFT_KEY, oldValue: newValue, newValue: next })));
  }
  fireEvent.compositionEnd(box());
  await settled();
  expect([boxText(), stored()?.text.a]).toEqual([replacement, replacement || undefined]);
  expect(stored()?.copies?.a).toBeUndefined();
});

test("the final Korean letter remains visible with a warning if Web Locks rejects every write", async () => {
  const { box } = mount();
  typeText("앞 ");
  vi.spyOn(navigator.locks, "request").mockRejectedValue(new Error("unavailable"));
  fireEvent.compositionStart(box());
  composeText("한");
  fireEvent.compositionEnd(box());
  await settled();
  expect([boxText(), stored()?.text.a]).toEqual(["앞 한", "앞 "]);
  expect(useDraftCopies.getState().failed.a).toBe(true);
});

test("a draft that became another text during a composition gives way to what is written", async () => {
  const { box } = mount();
  typeText("지시 ");
  fireEvent.compositionStart(box());
  composeText("하");
  act(() => useDrafts.getState().set("a", ""));
  expect(draftOf("a").text).toBe("지시 하");
  fireEvent.compositionEnd(box());
  await settled();
  expect([boxText(), draftOf("a").text]).toEqual(["지시 하", "지시 하"]);
});

test("an answer that is there at once empties the box of a send that waited", async () => {
  const { box, onSubmit } = mount();
  onSubmit.mockImplementation(() => useDrafts.getState().set("a", ""));
  fireEvent.compositionStart(box());
  composeText("한");
  fireEvent.keyDown(box(), { key: "Enter", ctrlKey: true, isComposing: true });
  fireEvent.compositionEnd(box());
  await settled();
  expect(onSubmit).toHaveBeenCalledTimes(1);
  expect([boxText(), draftOf("a").text]).toEqual(["", ""]);
});

test("a_dropped_file_is_not_typed_in", async () => {
  const { box } = mount();
  const read = vi.spyOn(FileReader.prototype, "readAsText");
  const files = [new File(["파일의 내용"], "a.txt", { type: "text/plain" })];
  const drop = createEvent.drop(box(), { dataTransfer: { files, types: ["Files"], getData: () => "" } });
  fireEvent(box(), drop);
  expect(drop.defaultPrevented).toBe(true);
  expect(read).not.toHaveBeenCalled();
  await settled();
  expect(boxText()).toBe("");
});

test("a request for the focus is taken each time it rises", () => {
  const { show, box } = mount();
  expect(box()).not.toHaveFocus();
  show([], 1);
  expect(box()).toHaveFocus();
  act(() => box().blur());
  show([], 1);
  expect(box()).not.toHaveFocus();
  // A low pane scrolls as a whole: the box may be out of sight.
  const seen = vi.fn();
  Object.assign(Element.prototype, { scrollIntoView: seen });
  show([], 2);
  expect(box()).toHaveFocus();
  expect(seen.mock.contexts[0]).toContainElement(box());
  Reflect.deleteProperty(Element.prototype, "scrollIntoView");
});

test("writing_draws_only_the_buttons", async () => {
  sizedList({ width: 800, height: 600, row: 100 });
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ChatTab task={chatTask("a")} />
    </RpcProvider>,
  );
  await openFeed(wire, "a", []);
  const send = screen.getByRole("button", { name: /^보내기/ });
  expect(send).toBeDisabled();
  await settled();
  drawn.list = 0;
  for (const letter of "글자를 열 번 쓴다") typeText(letter);
  expect(boxText()).toBe("글자를 열 번 쓴다");
  await waitFor(() => expect(send).toBeEnabled());
  expect(drawn.list).toBe(0);
});

test("the composer draws just the outer focus ring", () => {
  const { handle, box } = mount();
  act(() => handle.current!.focus());
  expect(box()).toHaveFocus();
  expect(getComputedStyle(box()).boxShadow).toBe("none");
});
