import { act, cleanup, fireEvent, waitFor } from "@testing-library/react";
import { appendLast, draftOf, useDrafts, useSending } from "../detail/drafts";
import { forgetWindow } from "./submission";
import { button, commandLine, mount, names, row } from "./test-composer";
import { composeText, typeText } from "./testing";

beforeEach(() => {
  localStorage.clear();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  useSending.setState({ keys: {} });
  forgetWindow();
});
afterEach(cleanup);

const settled = () => act(() => new Promise<void>((done) => setTimeout(done, 20)));

// `/x` gets its mark only as it is sent, `/x a` as soon as the list is there.
describe.each(["/x a", "/x"])("a list that comes after the answer to `%s` was lost", (written) => {
  async function lost() {
    const chat = await mount();
    typeText(written);
    chat.press();
    await chat.sent(1);
    const first = chat.params();
    expect(first.content).toEqual({ type: "text", text: written });
    await chat.lose();
    chat.show({ state: names("x") });
    return { ...chat, first };
  }

  test("makes no second instruction of the next press", async () => {
    const chat = await lost();
    // It would not be true.
    expect(commandLine()).toBeUndefined();
    chat.press();
    await chat.sent(2);
    expect(chat.params()).toMatchObject({ requestId: chat.first.requestId, content: chat.first.content });
    await chat.answer();
    expect(chat.text()).toBe("");
  });

  test("does not keep the text in the box once it is seen to have arrived", async () => {
    const chat = await lost();
    const items = [row(chat.first.requestId)];
    chat.show({ state: { ...names("x"), queue: { paused: null, direct: null, items } } });
    await waitFor(() => expect(chat.text()).toBe(""));
  });
});

test("a mark of a list is used once nothing is open, and stays with what went out", async () => {
  const chat = await mount();
  typeText("/x a");
  const { version } = draftOf("c");
  chat.show({ state: names("x") });
  expect(commandLine()).toBe("명령으로 보냅니다: /x 글로 바꾸기");
  expect(draftOf("c").version).toBe(version);
  chat.press();
  await chat.sent(1);
  const first = chat.params();
  expect(first.content).toEqual({ type: "command", name: "x", args: "a" });
  await chat.lose();
  chat.view.unmount();
  // Opened anew the window has no list yet, and still repeats the command.
  vi.resetModules();
  const again = await (await import("./test-composer")).mount();
  again.press();
  await again.sent(1);
  expect(again.params()).toMatchObject({ requestId: first.requestId, content: first.content });
});

test("a refused text takes the mark that came in between", async () => {
  const chat = await mount();
  typeText("/x a");
  chat.press();
  await chat.sent(1);
  chat.show({ state: names("x") });
  expect(commandLine()).toBeUndefined();
  await chat.refuse("agents.text_may_be_command");
  expect(commandLine()).toBe("명령으로 보냅니다: /x 글로 바꾸기");
});

describe("two windows", () => {
  /** What one window stores is told to the others a little later. */
  function relay() {
    const { setItem } = Storage.prototype;
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, newValue) {
      const oldValue = this.getItem(key);
      setItem.call(this, key, newValue);
      setTimeout(() => window.dispatchEvent(new StorageEvent("storage", { key, oldValue, newValue })));
    });
  }
  async function both() {
    relay();
    const main = await mount();
    act(() => main.box().focus());
    typeText("/x a");
    await settled();
    // Modules of its own, as a popout has.
    vi.resetModules();
    const popout = await (await import("./test-composer")).mount();
    expect(popout.text()).toBe("/x a");
    main.press();
    await main.sent(1);
    popout.show({ state: names("x") });
    await settled();
    return { main, popout };
  }

  test("a text sent in one leaves both boxes, though the other had marked it", async () => {
    const { main, popout } = await both();
    await main.answer();
    await settled();
    expect([main.text(), popout.text()]).toEqual(["", ""]);
    expect(JSON.parse(localStorage.getItem("devbox.agentDrafts")!).state.text).toEqual({ c: "" });
  });

  test("the one that marked it repeats what the other one sent", async () => {
    const { main, popout } = await both();
    const first = main.params();
    await main.lose();
    act(() => popout.box().focus());
    expect(commandLine()).toBeUndefined();
    popout.press();
    await popout.sent(1);
    expect(popout.params()).toMatchObject({ requestId: first.requestId, content: first.content });
  });
});

describe("a press on the button while a text waits for the composition to end", () => {
  async function pressed(outside?: string) {
    const chat = await mount();
    typeText("글 ");
    fireEvent.compositionStart(chat.box());
    composeText("하");
    if (outside) act(() => useDrafts.getState().set("c", appendLast(draftOf("c").text, outside)));
    // The mouse button goes down, which ends the composition, and comes up later.
    fireEvent.pointerDown(button(/^보내기/));
    fireEvent.compositionEnd(chat.box());
    await settled();
    fireEvent.click(button(/^보내기/));
    await settled();
    return chat;
  }

  test("sends nothing before that text was seen, and all of it with the next press", async () => {
    const chat = await pressed("되돌린 글");
    expect(chat.wire.requests("agents.submit")).toHaveLength(0);
    expect(chat.text()).toBe("글 하\n\n되돌린 글");
    fireEvent.pointerDown(button(/^보내기/));
    fireEvent.click(button(/^보내기/));
    await chat.sent(1);
    expect(chat.params().content).toEqual({ type: "text", text: "글 하\n\n되돌린 글" });
  });

  test("sends as always when none came", async () => {
    const chat = await pressed();
    await chat.sent(1);
    expect(chat.params().content).toEqual({ type: "text", text: "글 하" });
  });

  test("does not hold back a press of a key", async () => {
    const chat = await pressed("되돌린 글");
    fireEvent.keyDown(button(/^보내기/), { key: "Enter" });
    fireEvent.click(button(/^보내기/));
    await chat.sent(1);
  });
});
