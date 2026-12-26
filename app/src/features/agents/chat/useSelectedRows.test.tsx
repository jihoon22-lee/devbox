import { act, cleanup, createEvent, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { useToasts } from "../../../ui";
import { useSendToNote } from "../../notes/sendToNote";
import { openedOf } from "./opened";
import { answerRow, answerRows, mountList, row, sizedList, timelinePage } from "./testing";

const ROW = 100;
const VIEW = 600;
const end = (count: number) => count * ROW - VIEW;
beforeEach(() => {
  sizedList({ width: 800, height: VIEW, row: ROW });
  localStorage.clear();
  openedOf("a").clear();
  useToasts.setState({ items: [] });
});
afterEach(() => {
  getSelection()?.removeAllRanges();
  cleanup();
  useSendToNote.setState({ parcel: undefined });
});

type Chat = Awaited<ReturnType<typeof mountList>>;
const page = timelinePage;
const rowOf = (chat: Chat, position: number) => chat.log().querySelector<HTMLElement>(`[data-row="${position}"]`);
/** The first text node of a drawn row. */
const textOf = (chat: Chat, position: number) => {
  const box = rowOf(chat, position)!.querySelector("[data-row-text]")!;
  return document.createTreeWalker(box, NodeFilter.SHOW_TEXT).nextNode()!;
};
/** `selectionchange` comes a moment after the selection. */
const told = () => act(() => new Promise<void>((done) => setTimeout(done, 5)));
const select = async (from: Node, start: number, to: Node, until: number) => {
  getSelection()!.setBaseAndExtent(from, start, to, until);
  await told();
};
/** The copy of the browser: at the element the selection starts in. `undefined`: it was left to the browser. */
function copy(): string | undefined {
  const { startContainer } = getSelection()!.getRangeAt(0);
  const target = startContainer instanceof Element ? startContainer : startContainer.parentElement!;
  const data = new Map<string, string>();
  const event = createEvent.copy(target, {
    clipboardData: { setData: (type: string, text: string) => data.set(type, text) },
  });
  fireEvent(target, event);
  if (!event.defaultPrevented) return undefined;
  expect([...data.keys()].filter((type) => type !== "text/plain")).toEqual([]);
  return data.get("text/plain") ?? "";
}
/** A list of so many rows that is read from its beginning: at its end only the last 300 are held. */
async function fromTheTop(count: number) {
  const chat = await mountList(page(answerRows(1, 300), 1));
  await chat.scrollTo(0);
  await chat.push(...answerRows(301, count));
  return chat;
}
const ends = () => {
  const { anchorNode, anchorOffset, focusNode, focusOffset } = getSelection()!;
  return [anchorNode, anchorOffset, focusNode, focusOffset];
};
const refused = () => useToasts.getState().items.map(({ title }) => title);
const command = (position: number) =>
  row(position, {
    kind: "command",
    command: `c${position}`,
    output: { text: `o${position}`, leftOut: 0 },
    status: "done",
  });

test("the row a selection starts in stays drawn however far the list is scrolled", async () => {
  const chat = await fromTheTop(600);
  await select(textOf(chat, 3), 0, textOf(chat, 4), 1);
  await chat.scrollTo(50_000);
  expect(rowOf(chat, 3)).toBeInTheDocument();
  expect(rowOf(chat, 4)).toBeInTheDocument();
  expect(rowOf(chat, 5)).toBeNull();
  getSelection()!.removeAllRanges();
  await told();
  await chat.scrollTo(50_500);
  expect(rowOf(chat, 3)).toBeNull();
});

test("a press keeps its row before anything is selected, and only while it lasts", async () => {
  const chat = await fromTheTop(600);
  fireEvent.pointerDown(rowOf(chat, 3)!, { button: 0 });
  await select(textOf(chat, 3), 1, textOf(chat, 3), 1);
  await chat.scrollTo(50_000);
  expect(rowOf(chat, 3)).toBeInTheDocument();
  fireEvent.pointerUp(chat.log());
  await chat.scrollTo(50_500);
  expect(rowOf(chat, 3)).toBeNull();
});

test("the list stands still while text is being selected and follows its end again after", async () => {
  const chat = await mountList(page(answerRows(1, 20), 1));
  expect(chat.log().scrollTop).toBe(end(20));
  fireEvent.pointerDown(rowOf(chat, 18)!, { button: 0 });
  await select(textOf(chat, 18), 0, textOf(chat, 19), 1);
  await chat.push(answerRow(21));
  expect(chat.log().scrollTop).toBe(end(20));
  await chat.push(answerRow(22));
  expect(chat.log().scrollTop).toBe(end(20));
  expect(chat.following()).toBe(true);
  fireEvent.pointerUp(document.body);
  expect(chat.log().scrollTop).toBe(end(20));
  await chat.push(answerRow(23));
  expect(chat.fromEnd()).toBe(0);
  expect(chat.log().scrollTop).toBe(end(23));
});

test("a press without a selection, or one beside the list, holds nothing up", async () => {
  const chat = await mountList(page(answerRows(1, 20), 1));
  fireEvent.pointerDown(rowOf(chat, 18)!, { button: 0 });
  await chat.push(answerRow(21));
  expect(chat.log().scrollTop).toBe(end(21));
  fireEvent.pointerCancel(document.body);
  fireEvent.pointerDown(screen.getByLabelText("작성칸"), { button: 0 });
  await select(textOf(chat, 18), 0, textOf(chat, 19), 1);
  await chat.push(answerRow(22));
  expect(chat.log().scrollTop).toBe(end(22));
});

test("a selection across rows is copied whole and in order, also where nothing is drawn", async () => {
  const chat = await mountList(page([...answerRows(1, 2), command(3), command(4), ...answerRows(5, 300)], 1));
  await chat.scrollTo(0);
  // Unfolded while it was on screen.
  fireEvent.click(rowOf(chat, 4)!.querySelector("button[aria-expanded]")!);
  await select(textOf(chat, 2), 1, textOf(chat, 2), 2);
  await chat.scrollTo(20_000);
  expect(rowOf(chat, 4)).toBeNull();
  const last = chat.drawn().at(-1)!;
  await select(textOf(chat, 2), 1, textOf(chat, last), 2);
  const rows = Array.from({ length: last - 5 }, (_, at) => `r${at + 5}`);
  expect(copy()).toBe(["2", "$ c3", "$ c4\no4", ...rows, `r${last}`.slice(0, 2)].join("\n\n"));
  // It is still selected, and gives the same again.
  expect(getSelection()!.toString()).not.toBe("");
  expect(copy()).toContain("r100\n\nr101\n\nr102");
  expect(refused()).toEqual([]);
});

test("the note gets the copy across rows as it stood when the menu opened", async () => {
  const chat = await mountList(page([answerRow(1), command(2), ...answerRows(3, 60)], 1));
  await chat.scrollTo(0);
  fireEvent.click(rowOf(chat, 2)!.querySelector("button[aria-expanded]")!);
  await select(textOf(chat, 1), 1, textOf(chat, 1), 2);
  await chat.scrollTo(end(60));
  expect(rowOf(chat, 2)).toBeNull();
  await select(textOf(chat, 1), 1, textOf(chat, 60), 2);
  const copied = copy();
  expect(copied).toContain("1\n\n$ c2\no2\n\nr3");
  fireEvent.contextMenu(chat.log());
  const send = await screen.findByRole("menuitem", { name: "노트로 보내기" });
  getSelection()!.removeAllRanges();
  fireEvent.click(send);
  await waitFor(() => expect(useSendToNote.getState().parcel?.text).toBe(copied));
  expect(await useSendToNote.getState().parcel?.sources).toEqual([{ kind: "task", id: "a", label: "작업 a" }]);
});

test("the note takes only the selected letters in one row and nothing from outside the list", async () => {
  const chat = await mountList(page([answerRow(1)], 1));
  const first = textOf(chat, 1);
  await select(first, 0, screen.getByLabelText("작성칸"), 0);
  expect(fireEvent.contextMenu(chat.log())).toBe(true);
  await select(first, 1, first, 2);
  fireEvent.keyDown(chat.log(), { key: "F10", shiftKey: true });
  fireEvent.click(await screen.findByRole("menuitem", { name: "노트로 보내기" }));
  await waitFor(() => expect(useSendToNote.getState().parcel?.text).toBe("1"));
});

test("an end row that is cut on the screen says so at the place of the cut", async () => {
  const lines = (name: string) => Array.from({ length: 100 }, (_, at) => `${name}${at + 1}`).join("\n");
  const chat = await mountList(
    page(
      [
        row(1, { kind: "answer", text: `앞\n\n\`\`\`\n${lines("a")}\n\`\`\`\n\n뒤`, questions: [] }),
        row(2, { kind: "command", command: "c", output: { text: lines("o"), leftOut: 0 }, status: "done" }),
      ],
      1,
    ),
  );
  fireEvent.click(rowOf(chat, 2)!.querySelector("button[aria-expanded]")!);
  const output = screen.getByText(/^o61 o62 /).firstChild!;
  await select(textOf(chat, 1), 0, output, 3);
  const text = copy()!;
  // jsdom also copies the buttons.
  expect(text).toMatch(/a30\s*처음 30줄만 보입니다 · 나머지 70줄(모두 보기 \(100줄\))?\s*뒤/);
  expect(text).toMatch(/마지막 40줄만 보입니다 · 나머지 60줄(모두 보기 \(100줄\))?\s*o61$/);
  expect(text).not.toMatch(/a31|o60/);
  // From behind the place of the cut on, nothing is missing.
  await select(screen.getByText("뒤").firstChild!, 0, output, 3);
  expect(copy()).toMatch(/^뒤\n\n(?!.*처음 30줄만)/s);
});

test("what is selected in one row or beside the list is left to the browser", async () => {
  const chat = await mountList(page(answerRows(1, 20), 1));
  await select(textOf(chat, 18), 0, textOf(chat, 18), 2);
  expect(copy()).toBeUndefined();
  const beside = document.body.appendChild(document.createElement("p"));
  beside.textContent = "아래";
  await select(beside.firstChild!, 0, beside.firstChild!, 2);
  expect(copy()).toBeUndefined();
  beside.remove();
});

test("with one end beside the list it is the browser's only while every row between is drawn", async () => {
  const beside = document.body.appendChild(document.createElement("p"));
  beside.textContent = "아래";
  const chat = await mountList(page(answerRows(1, 300), 1));
  // `beside` stands before the list: the rows from the first one on are selected.
  await select(beside.firstChild!, 0, textOf(chat, 298), 1);
  const before = ends();
  expect(copy()).toBe("");
  // Somebody made it with care, and it may be made whole.
  expect(ends()).toEqual(before);
  expect(refused()).toEqual(["클립보드에 복사하지 못했습니다"]);
  // Another list beside this one has already refused it, and said so.
  const other = (event: Event) => event.preventDefault();
  document.body.addEventListener("copy", other);
  copy();
  document.body.removeEventListener("copy", other);
  expect(refused()).toHaveLength(1);
  await chat.scrollTo(0);
  await select(beside.firstChild!, 0, textOf(chat, 3), 1);
  expect(copy()).toBeUndefined();
  expect(getSelection()!.isCollapsed).toBe(false);
  beside.remove();
});

test("a selection of the whole window over the list is the browser's only while every row is drawn", async () => {
  const above = document.createElement("p");
  above.textContent = "위";
  const below = document.createElement("p");
  below.textContent = "아래";
  document.body.prepend(above);
  const chat = await mountList(page(answerRows(1, 300), 1));
  document.body.append(below);
  await select(above.firstChild!, 0, below.firstChild!, 1);
  expect(copy()).toBe("");
  expect(ends()).toEqual([above.firstChild, 0, below.firstChild, 1]);
  expect(refused()).toEqual(["클립보드에 복사하지 못했습니다"]);
  // A press three times on a text ends at the start of the next one: no text of the list is selected.
  await select(above.firstChild!, 0, chat.log().querySelector("[data-row]")!, 0);
  expect(copy()).toBeUndefined();
  await select(below.firstChild!, 0, below.firstChild!, 1);
  expect(copy()).toBeUndefined();
  cleanup();
  await mountList(page(answerRows(1, 3), 1));
  document.body.append(below);
  await select(above.firstChild!, 0, below.firstChild!, 1);
  expect(copy()).toBeUndefined();
  expect(getSelection()!.isCollapsed).toBe(false);
  above.remove();
  below.remove();
});

test("a selection whose first row is no longer held is dropped", async () => {
  const chat = await fromTheTop(900);
  await select(textOf(chat, 3), 0, textOf(chat, 4), 1);
  // Also at the end, where fewer rows are held without a selection.
  await chat.scrollTo(chat.log().scrollHeight);
  expect(chat.following()).toBe(true);
  await chat.push(...answerRows(901, 950));
  await chat.push(answerRow(951));
  expect(getSelection()!.toString()).not.toBe("");
  expect(copy()).toBe("r3\n\nr");
  await chat.push(...answerRows(952, 1100));
  expect(rowOf(chat, 3)).toBeNull();
  expect(getSelection()!.rangeCount).toBe(0);
});

test("a drag that ends beside the list ends at its edge", async () => {
  // The first rows that are drawn take no room.
  const blank = Array.from({ length: 16 }, (_, at) => row(at + 1, { kind: "thinking", text: " " }));
  const chat = await mountList(page([...blank, ...answerRows(17, 20)], 1));
  const beside = document.body.appendChild(document.createElement("p"));
  beside.textContent = "아래";
  const looked: number[][] = [];
  Object.defineProperty(document, "caretPositionFromPoint", {
    configurable: true,
    value: (x: number, y: number) => {
      looked.push([x, y]);
      return { offsetNode: textOf(chat, 20), offset: 2 };
    },
  });
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    return this.hasAttribute("hidden") ? new DOMRect() : new DOMRect(10, 50, 400, 600);
  });
  fireEvent.pointerDown(rowOf(chat, 18)!, { button: 0 });
  await select(textOf(chat, 18), 0, beside.firstChild!, 1);
  fireEvent(beside, new MouseEvent("pointerup", { bubbles: true, clientX: 100, clientY: 900 }));
  expect(looked).toEqual([[100, 649]]);
  expect(getSelection()!.focusNode).toBe(textOf(chat, 20));
  expect(copy()).toBe("r18\n\nr19\n\nr2");
  Reflect.deleteProperty(document, "caretPositionFromPoint");
  beside.remove();
});

test("the end of a drag over a folded line does not unfold it, a press does", async () => {
  const chat = await mountList(page([command(1), command(2)], 1));
  const fold = (position: number) => rowOf(chat, position)!.querySelector("button[aria-expanded]")!;
  await select(textOf(chat, 1), 0, textOf(chat, 1), 2);
  fireEvent.click(fold(1), { detail: 1 });
  expect(fold(1)).toHaveAttribute("aria-expanded", "false");
  expect(chat.following()).toBe(true);
  // To the right of its text the selection already reaches the next row.
  await select(textOf(chat, 1), 0, textOf(chat, 2), 0);
  fireEvent.click(fold(1), { detail: 1 });
  expect(fold(1)).toHaveAttribute("aria-expanded", "false");
  // The keyboard drags nothing, and the selection may be somewhere else.
  await select(textOf(chat, 1), 0, textOf(chat, 1), 2);
  fireEvent.click(fold(2), { detail: 1 });
  expect(fold(2)).toHaveAttribute("aria-expanded", "true");
  fireEvent.click(fold(1), { detail: 0 });
  expect(fold(1)).toHaveAttribute("aria-expanded", "true");
  getSelection()!.removeAllRanges();
  fireEvent.click(fold(1), { detail: 1 });
  expect(fold(1)).toHaveAttribute("aria-expanded", "false");
});

test("ctrl+a selects one row: of the focus, of the selection, or the first on screen", async () => {
  const chat = await mountList(page(answerRows(1, 40), 1));
  await chat.scrollTo(1030);
  const all = (el: Element) => fireEvent.keyDown(el, { key: "a", code: "KeyA", ctrlKey: true });
  const selected = () => getSelection()!.toString();
  // `false`: the browser does not select the whole window.
  expect(all(chat.log())).toBe(false);
  expect(selected()).toBe("r11");
  await select(textOf(chat, 13), 1, textOf(chat, 13), 1);
  all(chat.log());
  expect(selected()).toBe("r13");
  all(rowOf(chat, 14)!);
  expect(selected()).toBe("r14");
  expect(copy()).toBeUndefined();
});

test("ctrl+a in a field of a question belongs to the field", async () => {
  const chat = await mountList(
    page(
      [
        row(1, {
          kind: "answer",
          text: "어디?",
          questions: [],
        }),
      ],
      1,
    ),
  );
  const field = rowOf(chat, 1)!.appendChild(document.createElement("input"));
  expect(fireEvent.keyDown(field, { key: "a", code: "KeyA", ctrlKey: true })).toBe(true);
  expect(getSelection()!.toString()).toBe("");
  field.remove();
});

test("a row is copied with one press, and it is said on the button", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true, toFake: ["setTimeout", "clearTimeout"] });
  const writeText = vi.fn(async (_text: string) => {});
  vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
  try {
    const chat = await mountList(page([command(1)], 1));
    const button = () => within(rowOf(chat, 1)!).getByRole("button", { name: /^복사/ });
    expect(button()).toHaveTextContent(/^복사$/);
    await act(async () => fireEvent.click(button(), { detail: 1 }));
    expect(writeText).toHaveBeenCalledWith("$ c1\no1");
    expect(button()).toHaveTextContent(/^복사했습니다$/);
    await act(async () => vi.advanceTimersByTime(1500));
    expect(button()).toHaveTextContent(/^복사$/);
    writeText.mockRejectedValueOnce(new Error("no"));
    await act(async () => fireEvent.click(button(), { detail: 1 }));
    expect(button()).toHaveTextContent(/^복사$/);
    expect(refused()).toEqual(["클립보드에 복사하지 못했습니다"]);
  } finally {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  }
});

test("rows of our own words have no button to copy them", async () => {
  const chat = await mountList(
    page(
      [
        row(1, { kind: "compaction", status: "done" }),
        row(2, { kind: "hidden", name: "x" }),
        row(3, { kind: "notice", level: "info", code: "tool", text: "글" }),
        answerRow(4),
      ],
      1,
    ),
  );
  expect([1, 2, 3, 4].map((at) => within(rowOf(chat, at)!).queryAllByRole("button", { name: "복사" }).length)).toEqual([
    0, 0, 0, 1,
  ]);
});

test.each(["first read", "large append", "large append to nothing", "deferred parts"])(
  "ctrl+a copies the feed during %s without mounting every part",
  async (stage) => {
    const head = "selected paragraph\n\n";
    const answer = (text: string) => row(1, { kind: "answer", text, questions: [] }, { open: true });
    const append = stage.startsWith("large append");
    const before = stage === "large append" ? head : "";
    const chat = await mountList(append ? page([answer(before)], 1) : undefined);
    if (append) {
      await act(async () => chat.notice(2));
      await chat.asked(2);
    }
    // Hold the parser's first timer until after the keypress, even when act yields to the event loop.
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "requestAnimationFrame", "cancelAnimationFrame"] });
    try {
      const text =
        head +
        (stage === "deferred parts" ? ("```\n" + "x".repeat(300) + "\n```\n\n").repeat(300) : "x".repeat(300000));
      await chat.reply(page([answer(text)], append ? 2 : 1));
      const box = rowOf(chat, 1)!;
      expect(box.querySelector(stage === "deferred parts" ? "[data-pending-part]" : "[data-reading]")).not.toBeNull();
      if (before) expect(box).toHaveTextContent("selected paragraph");
      const count = () => box.querySelectorAll("pre").length;
      const drawn = count();
      fireEvent.keyDown(box, { key: "a", code: "KeyA", ctrlKey: true });
      expect(copy() === text).toBe(true);
      expect(count()).toBe(drawn);
    } finally {
      chat.view.unmount();
      vi.useRealTimers();
    }
  },
);
