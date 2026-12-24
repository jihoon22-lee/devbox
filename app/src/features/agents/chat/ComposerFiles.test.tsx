import { act, cleanup, screen, waitFor } from "@testing-library/react";
import { FolderWire, view as folderView } from "../../folders/test-wire";
import { useDrafts, useSending } from "../detail/drafts";
import { chatTask } from "../test-fixtures";
import { forgetWindow } from "./submission";
import { commandLine, mount, names, turn } from "./test-composer";
import { boxText, pressKey, typeText } from "./testing";

// The files of the task's folder, offered while the instruction is written.

beforeEach(() => {
  localStorage.clear();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  useSending.setState({ keys: {} });
  forgetWindow();
});
afterEach(cleanup);

/** The candidates of the list. */
const offered = () => screen.queryAllByRole("option").map((option) => option.textContent);
const files = (...paths: string[]) => ({ items: paths.map((path) => ({ path, kind: "file" })), truncated: false });
const settled = () => act(() => new Promise<void>((done) => setTimeout(done, 20)));
/** A conversation in which `@` and `query` were typed, and the folder is being searched. */
async function searching(query: string) {
  const wire = new FolderWire();
  const chat = await mount({}, wire);
  typeText(`@${query}`);
  await wire.answer("folders.open", folderView("v1"));
  await wire.sends("folders.find");
  return { ...chat, wire };
}

test("candidates_of_the_former_task_never_come_in", async () => {
  const chat = await searching("me");
  const { wire } = chat;
  chat.show({ task: chatTask("d") });
  typeText("@x");
  await wire.answer("folders.open", folderView("v2"), 2);
  await wire.sends("folders.find", 2);
  await act(async () =>
    wire.deliver({ type: "response", id: wire.request("folders.find", 0).id, result: files("docs/메모.md") }),
  );
  await settled();
  expect(offered()).toEqual([]);
  await wire.answer("folders.find", files("x.md"), 2);
  await waitFor(() => expect(offered()).toEqual(["x.md"]));
  expect(boxText()).toBe("@x");
  expect(wire.requests("folders.open").map((request) => request.params)).toEqual([{ task: "c" }, { task: "d" }]);
});

test("a_file_is_only_named", async () => {
  const chat = await searching("메");
  await chat.wire.answer("folders.find", files("docs/내 메모.md"));
  await waitFor(() => expect(offered()).toEqual(["내 메모.mddocs"]));
  const before = chat.wire.sent.length;
  // Past the time in which a list that has just opened takes no pick.
  const now = Date.now() + 100;
  const clock = vi.spyOn(Date, "now").mockReturnValue(now);
  pressKey({ key: "Tab" });
  clock.mockRestore();
  typeText("읽어 줘");
  chat.press();
  await chat.sent(1);
  expect(chat.params().content).toEqual({ type: "text", text: '@"docs/내 메모.md" 읽어 줘' });
  const asked = chat.wire.sent.slice(before).filter((message) => message.type === "request");
  expect(asked.map((message) => message.method)).toEqual(["agents.submit"]);
  expect(chat.wire.requests("folders.read")).toHaveLength(0);
});

test("a_slow_search_blocks_nothing", async () => {
  const chat = await searching("me");
  typeText("mo");
  expect(boxText()).toBe("@memo");
  chat.press();
  await chat.sent(1);
  expect(chat.params().content).toEqual({ type: "text", text: "@memo" });
});

test("letters typed while the folder is searched are asked for once, with the last of them", async () => {
  const chat = await searching("m");
  typeText("e");
  typeText("m");
  await settled();
  expect(chat.wire.requests("folders.find")).toHaveLength(1);
  await chat.wire.answer("folders.find", files("m.md"));
  await chat.wire.sends("folders.find", 2);
  await settled();
  expect(chat.wire.requests("folders.find").map((request) => (request.params as { query: string }).query)).toEqual([
    "m",
    "mem",
  ]);
});

test("a search that failed is not made again before the next letter", async () => {
  const chat = await searching("m");
  await chat.wire.refuse("folders.find", "folders.no_permission");
  await waitFor(() => expect(screen.getByRole("status").textContent).not.toBe(""));
  // The conversation is read again, and nothing of it is another one.
  chat.show({ state: { turn } });
  await settled();
  expect(chat.wire.requests("folders.find")).toHaveLength(1);
  typeText("e");
  await chat.wire.sends("folders.find", 2);
});

test("the notes of the files are not there while a command is marked", async () => {
  const wire = new FolderWire();
  const chat = await mount({ state: names("x") }, wire);
  typeText("/x @m");
  await wire.answer("folders.open", folderView("v1"));
  await wire.answer("folders.find", { items: [], truncated: true });
  await settled();
  expect(commandLine()).toBeDefined();
  expect(screen.queryByText(/파일이 많아/)).toBeNull();
  expect(chat.text()).toBe("/x @m");
});

test("the empty box says what can be written in it", async () => {
  const chat = await mount();
  expect(chat.box()).toHaveAttribute(
    "aria-placeholder",
    "다음 지시를 쓰세요. Enter 줄바꿈, Ctrl+Enter 보내기, / 명령, @ 파일",
  );
});
