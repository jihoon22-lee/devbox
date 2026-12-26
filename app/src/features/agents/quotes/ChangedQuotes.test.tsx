import { EditorView } from "@codemirror/view";
import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { Composer } from "../chat/Composer";
import { feedOf } from "../chat/feed";
import { partsOf, useParts } from "../chat/parts/parts";
import { forgetWindow } from "../chat/submission";
import { TaskFilesContext } from "../chat/taskFiles";
import { button, mount, turn } from "../chat/test-composer";
import { fakeClock } from "../chat/test-layout";
import { useDrafts, useSending } from "../detail/drafts";
import { chatTask, conversation } from "../test-fixtures";
import { AutoWire } from "../test-panes";
import { addQuote } from "./addQuote";
import { checkQuotes } from "./checkQuotes";
import { hashOf, type Quote } from "./quote";

const old = Array.from({ length: 15 }, (_, i) => String(i + 1)).join("\n");
const selected = "10\n11\n12\n13\n14";
const changed = "추가\n" + old;
const source = { kind: "file", path: "f", from: 10, to: 14, task: "c" } as const;
const title = "인용한 뒤 바뀐 내용이 있습니다";
const image = { id: "one", name: "a.png", size: 12, mime: "image/png" };
const features = { ...conversation("c").features, images: true, steer: true };
function wireFor(text = changed) {
  const wire = new AutoWire();
  wire.handlers = {
    "secrets.mask": ({ text }) => ({ text, count: 0 }),
    "folders.open": () => ({ id: "v", path: "/fixture/worktree", git: true }),
    "folders.read": () => ({ text, unreadable: null }),
    "notes.read": ({ path }) => ({ text, path }),
  };
  return wire;
}
const quotes = () => partsOf("c").quotes;
beforeEach(async () => {
  localStorage.clear();
  forgetWindow();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  useSending.setState({ keys: {} });
  useParts.setState({ parts: {} });
  const quote: Quote = {
    id: "q",
    source,
    text: selected,
    masked: 0,
    hash: await hashOf(selected),
    note: "의견",
    atMs: 1,
  };
  useParts.getState().change("c", (now) => ({ ...now, quotes: [quote] }));
  useDrafts.getState().set("c", "보낼 글");
});
test("newly protected quote text and title require confirmation, user words stay intact", async () => {
  const wire = wireFor();
  wire.handlers["secrets.mask"] = ({ text }) => ({
    text: String(text).replaceAll("protected", "[REDACTED]"),
    count: String(text).split("protected").length - 1,
  });
  useParts.getState().change("c", (now) => ({
    ...now,
    quotes: [
      {
        ...now.quotes[0]!,
        source: { kind: "terminal", title: "protected" },
        text: "part protected",
        note: "my protected words",
        hash: undefined,
      },
    ],
  }));
  const chat = await mount({}, wire);
  chat.press();
  const dialog = await screen.findByRole("dialog", { name: title });
  expect(dialog).toHaveTextContent("part [REDACTED]");
  expect(dialog).toHaveTextContent("터미널 [REDACTED]");
  expect(wire.requests("agents.submit")).toHaveLength(0);
  fireEvent.click(button(/^그때 내용으로 보내기$/));
  await chat.sent(1);
  const content = chat.params().content;
  expect(content).toMatchObject({ text: expect.stringContaining("part [REDACTED]") });
  expect(content).toMatchObject({ text: expect.stringContaining("my protected words") });
  expect(content).toMatchObject({ text: expect.not.stringContaining("터미널 protected") });
  await chat.answer();
});
test.each(["secrets_locked", "internal"])("a failed send mask blocks the request: %s", async (code) => {
  const wire = wireFor(old);
  delete wire.handlers["secrets.mask"];
  const before = partsOf("c");
  const chat = await mount({}, wire);
  chat.press();
  await waitFor(() => expect(wire.requests("secrets.mask")).toHaveLength(1));
  await chat.refuse(code, "secrets.mask");
  expect(screen.getByRole("alert")).toHaveTextContent(code === "secrets_locked" ? "비밀 저장소가 잠겨" : "비밀");
  expect(wire.requests("agents.submit")).toHaveLength(0);
  expect(partsOf("c")).toEqual(before);
  expect(chat.text()).toBe("보낼 글");
});
test("another change during the question asks again with both files", async () => {
  let second = old;
  const wire = wireFor();
  wire.handlers["folders.read"] = ({ path }) => ({ text: path === "f" ? changed : second });
  useParts.getState().change("c", (now) => ({
    ...now,
    quotes: [...now.quotes, { ...now.quotes[0]!, id: "b", source: { ...source, path: "b" } }],
  }));
  const chat = await mount({}, wire);
  chat.press();
  const first = await screen.findByRole("dialog", { name: title });
  expect(first).not.toHaveTextContent("b 10");
  second = changed;
  fireEvent.click(button(/^그때 내용으로 보내기$/));
  await waitFor(() => expect(screen.getByRole("dialog", { name: title })).toHaveTextContent("b 10"));
  expect(screen.getByRole("dialog")).toHaveTextContent("f 10");
  expect(wire.requests("agents.submit")).toHaveLength(0);
  fireEvent.click(button(/^그때 내용으로 보내기$/));
  await chat.sent(1);
  expect(JSON.stringify(chat.params().content).match(/지금은 바뀌었음/g)).toHaveLength(2);
  await chat.answer();
});
test.each([
  ["새 글", "새 글\n\n보낼 글"],
  ["보낼 글 다음 글", "보낼 글 다음 글"],
  ["다음 글 보낼 글", "다음 글 보낼 글"],
])("editing during an interrupt keeps the original instruction once: %s", async (edit, expected) => {
  const wire = wireFor(old);
  const chat = await mount({ state: { turn, features } }, wire);
  const before = partsOf("c");
  fireEvent.click(button(/^중단하고 보내기/));
  expect(screen.queryByRole("dialog")).toBeNull();
  await waitFor(() => expect(wire.requests("agents.interrupt")).toHaveLength(1));
  chat.type(edit);
  await act(async () => wire.reply("agents.interrupt", {}));
  chat.become({ features });
  await waitFor(() => expect(useSending.getState().keys.c).toBeFalsy());
  expect(wire.requests("agents.submit")).toHaveLength(0);
  expect(chat.text()).toBe(expected);
  expect(partsOf("c")).toEqual(before);
  expect(screen.getByRole("alert")).toHaveTextContent("보내지 않았습니다");
});
test.each(["work", "interrupt"])("recheck after waiting for %s", async (way) => {
  const wire = wireFor(old);
  const chat = await mount(way === "work" ? {} : { state: { turn, features } }, wire);
  if (way === "work") {
    const clock = fakeClock();
    chat.press();
    await chat.sent(1);
    await act(async () =>
      wire.deliver({
        type: "response",
        id: wire.request("agents.submit").id,
        error: {
          code: "agents.work_running",
          detail: { state: "work", turn: false, items: ["실행"], known: true, total: 1 },
        },
      }),
    );
    await clock.later();
    wire.handlers["folders.read"] = () => ({ text: changed });
    fireEvent.click(button(/^모두 끝내고 보내기/));
  } else {
    fireEvent.click(button(/^중단하고 보내기/));
    expect(screen.queryByRole("dialog")).toBeNull();
    await waitFor(() => expect(wire.requests("agents.interrupt")).toHaveLength(1));
    wire.handlers["folders.read"] = () => ({ text: changed });
    await act(async () => wire.reply("agents.interrupt", {}));
    chat.become({ features });
  }
  await screen.findByRole("dialog", { name: title });
  const count = way === "work" ? 1 : 0;
  expect(wire.requests("agents.submit")).toHaveLength(count);
  fireEvent.click(button(/^그때 내용으로 보내기$/));
  await chat.sent(count + 1);
  expect(chat.params().content).toMatchObject({ text: expect.stringContaining("지금은 바뀌었음") });
  if (way === "work") {
    expect(chat.params()).toMatchObject({ confirmed: "work", stopRunning: true });
    expect(chat.params().requestId).not.toBe(chat.params(0).requestId);
  } else expect(wire.requests("agents.interrupt")).toHaveLength(1);
  await chat.answer();
});
test("the same ranges after a trust question keep the instruction number", async () => {
  const { later } = fakeClock();
  const wire = wireFor(old);
  const chat = await mount({ state: { process: "off" } }, wire);
  chat.press();
  await chat.sent(1);
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.submit").id,
      error: {
        code: "agents.folder_trust",
        detail: { folder: "/fixture/worktree", files: [".mcp.json"], more: 0, digest: "d", without: true, note: null },
      },
    }),
  );
  await later();
  fireEvent.click(button(/^설정 없이 보내기$/));
  await chat.sent(2);
  expect(wire.requests("folders.read")).toHaveLength(2);
  expect(chat.params()).toEqual({ ...chat.params(0), trust: { digest: "d", answer: "without" } });
  await chat.answer();
});
test.each(["cancel", "escape", "late"])("a closed note picker cannot replace another selection: %s", async (way) => {
  const wire = wireFor();
  const note = { kind: "note" as const, root: "vault", path: "a.md", from: 10, to: 14 };
  useParts.getState().change("c", (now) => ({ ...now, quotes: [{ ...now.quotes[0]!, source: note }] }));
  const chat = await mount({}, wire);
  chat.press();
  fireEvent.click(await screen.findByRole("button", { name: "지금 내용으로 다시 고르기" }));
  const add = await screen.findByRole("button", { name: "지시에 인용" });
  const count = wire.requests("secrets.mask").length;
  const mask = wire.handlers["secrets.mask"]!;
  if (way === "late") {
    delete wire.handlers["secrets.mask"];
    fireEvent.click(add);
    await waitFor(() => expect(wire.requests("secrets.mask")).toHaveLength(count + 1));
  }
  if (way === "escape") fireEvent.keyDown(document, { key: "Escape" });
  else fireEvent.click(button(/^취소$/));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  if (way === "late") {
    const text = (wire.request("secrets.mask", -1).params as { text: string }).text;
    await act(async () => wire.reply("secrets.mask", { text, count: 0 }));
    wire.handlers["secrets.mask"] = mask;
  }
  await act(async () => {
    await addQuote(wire.client, chatTask("c"), { source: { ...note, from: 1, to: 1 }, raw: "다른 부분" });
  });
  expect(quotes()).toMatchObject([
    { id: "q", text: selected, note: "의견", changed: "changed" },
    { text: "다른 부분", note: "" },
  ]);
});
test("a_changed_source_is_not_sent_with_old_lines", async () => {
  const chat = await mount({}, wireFor());
  chat.press();
  await screen.findByRole("dialog", { name: title });
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  expect(document.querySelector('[data-changed="changed"]')).toHaveTextContent("f 10–14줄");
  fireEvent.click(button(/^그때 내용으로 보내기$/));
  await chat.sent(1);
  expect(chat.params().content).toMatchObject({
    text: expect.stringContaining("f 10–14줄 (인용한 때의 내용. 지금은 바뀌었음)\n```\n" + selected),
  });
  await chat.refuse("agents.turn_running");
  expect(quotes()).toHaveLength(1);
});
test("reselect the changed file at the old line and keep its comment in place", async () => {
  const chat = await mount({}, wireFor());
  const open = vi.fn();
  chat.view.rerender(
    <RpcProvider client={chat.wire.client}>
      <TaskFilesContext.Provider value={{ inside: (p) => p, open, quote: open }}>
        <Composer task={chatTask("c")} feed={feedOf(chat.wire.client, "c")} />
      </TaskFilesContext.Provider>
    </RpcProvider>,
  );
  chat.press();
  fireEvent.click(await screen.findByRole("button", { name: "지금 내용으로 다시 고르기" }));
  expect(open).toHaveBeenCalledWith("f", 10, "q");
  expect(screen.getByText("바뀜")).toBeVisible();
  await act(async () => {
    await addQuote(
      chat.wire.client,
      chatTask("c"),
      { source: { ...source, from: 11, to: 15 }, raw: selected },
      { id: open.mock.calls[0]![2], active: () => true },
    );
  });
  expect(quotes()).toHaveLength(1);
  expect(quotes()[0]).toMatchObject({ note: "의견", source: { from: 11, to: 15 } });
  expect(quotes()[0]?.changed).toBeUndefined();
  chat.press();
  await chat.sent(1);
  expect(chat.params().content).toMatchObject({ text: expect.stringContaining("f 11–15줄\n") });
  await chat.answer();
});
test.each(["deleted", "timeout"])("a_source_that_cannot_be_read_asks: %s", async (kind) => {
  const wire = wireFor();
  if (kind === "deleted") wire.handlers["folders.read"] = () => undefined;
  else delete wire.handlers["folders.read"];
  const chat = await mount({}, wire);
  chat.press();
  await screen.findByRole("dialog", { name: title }, { timeout: 10000 });
  expect(screen.getByText("지금 내용을 읽지 못했습니다")).toBeVisible();
  expect(document.querySelector('[data-changed="gone"]')).toBeTruthy();
  expect(wire.requests("agents.submit")).toHaveLength(0);
  if (kind === "timeout") await act(async () => wire.reply("folders.read", { text: old }));
  expect(screen.getByRole("dialog", { name: title })).toBeVisible();
});
test("a_quote_of_its_time_is_not_compared", async () => {
  const sources: Quote["source"][] = [
    { kind: "terminal", title: "t" },
    { ...source, kind: "diff", side: "old" },
    { kind: "file", path: "put" },
    { kind: "turn", task: "c", turn: "1", path: "f" },
  ];
  useParts.getState().change("c", (now) => ({
    ...now,
    quotes: sources.map((source, i) => ({ ...now.quotes[0]!, id: String(i), source })),
  }));
  const chat = await mount({}, wireFor());
  chat.press();
  await chat.sent(1);
  for (const name of ["folders.open", "folders.read", "notes.read"]) expect(chat.wire.requests(name)).toHaveLength(0);
  await chat.answer();
});
test("the_text_stays_while_it_asks", async () => {
  const wire = wireFor();
  delete wire.handlers["folders.read"];
  useParts.getState().change("c", (now) => ({ ...now, images: [image] }));
  const chat = await mount({ state: { features } }, wire);
  const before = partsOf("c");
  chat.press();
  await waitFor(() => expect(wire.requests("folders.read")).toHaveLength(1));
  expect(button(/^인용을 확인하는 중…/)).toHaveAttribute("aria-disabled", "true");
  chat.press();
  expect(wire.requests("folders.open")).toHaveLength(1);
  await act(async () => wire.reply("folders.read", { text: changed }));
  fireEvent.click(await screen.findByRole("button", { name: "취소" }));
  expect(wire.requests("agents.submit")).toHaveLength(0);
  expect(chat.text()).toBe("보낼 글");
  expect(partsOf("c")).toEqual(before);
});
test.each(["queue", "steer", "stop"])("check before %s, even before interrupting", async (how) => {
  const chat = await mount({ state: { features, turn } }, wireFor());
  if (how === "queue") chat.press();
  else if (how === "steer") fireEvent.click(button(/^지금 개입/));
  else {
    fireEvent.click(button(/^중단하고 보내기/));
    expect(screen.queryByRole("dialog")).toBeNull();
  }
  await screen.findByRole("dialog", { name: title });
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  expect(chat.wire.requests("agents.interrupt")).toHaveLength(0);
});
test("a reselected Korean note sends only the highlighted columns", async () => {
  const text = "비공개 첫 줄\n둘째 줄 비공개";
  useParts.getState().change("c", (now) => ({
    ...now,
    quotes: [{ ...now.quotes[0]!, source: { kind: "note", root: "vault", path: "a.md", from: 1, to: 2 } }],
  }));
  const chat = await mount({}, wireFor(text));
  chat.press();
  fireEvent.click(await screen.findByRole("button", { name: "지금 내용으로 다시 고르기" }));
  const view = EditorView.findFromDOM(await screen.findByRole("textbox", { name: "a.md" }))!;
  act(() => view.dispatch({ selection: { anchor: 4, head: text.length - 4 } }));
  fireEvent.click(await screen.findByRole("button", { name: "지시에 인용" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(quotes()[0]?.source).toMatchObject({ from: 1, to: 2, startColumn: 4, endColumn: 4 });
  chat.press();
  await chat.sent(1);
  expect(chat.params().content).toMatchObject({ text: expect.stringContaining("첫 줄\n둘째 줄") });
  expect(JSON.stringify(chat.params().content)).not.toContain("비공개");
  await chat.answer();
});

test("a replacement quote withdraws the interrupt question", async () => {
  const chat = await mount(
    {
      state: {
        turn,
        features: { ...features, stopsSubagents: true },
        work: [{ id: "a", command: "research", process: false, subagent: true }],
      },
    },
    wireFor(old),
  );
  fireEvent.click(button(/^중단하고 보내기/));
  expect(screen.getByRole("dialog")).toBeVisible();
  act(() => useParts.getState().change("c", (now) => ({ ...now, quotes: [{ ...now.quotes[0]!, id: "new" }] })));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(chat.wire.requests("agents.interrupt")).toHaveLength(0);
});

test("a changed note reopens at its line and closes after replacement", async () => {
  const wire = wireFor();
  useParts.getState().change("c", (now) => ({
    ...now,
    quotes: [{ ...now.quotes[0]!, source: { kind: "note", root: "vault", path: "a.md", from: 10, to: 14 } }],
  }));
  const chat = await mount({}, wire);
  chat.press();
  fireEvent.click(await screen.findByRole("button", { name: "지금 내용으로 다시 고르기" }));
  fireEvent.click(await screen.findByRole("button", { name: "지시에 인용" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(quotes()).toMatchObject([{ note: "의견", text: "9", source: { kind: "note", from: 10, to: 10 } }]);
  expect(wire.requests("folders.open")).toHaveLength(0);
  expect(wire.requests("agents.submit")).toHaveLength(0);
});

test("the patch prefix and the shell view are read at their own origins", async () => {
  const wire = wireFor(old);
  await mount({}, wire);
  const [first, second, third] = await checkQuotes(wire.client, [
    { ...quotes()[0]!, source: { ...source, kind: "diff", path: "sub/f", side: "new", prefix: "sub" } },
    { ...quotes()[0]!, source: { ...source, kind: "diff", path: "outside", side: "new", prefix: "sub" } },
    { ...quotes()[0]!, source: { ...source, task: undefined, view: "shell" } },
  ]);
  expect(first?.changed).toBeUndefined();
  expect(second?.changed).toBe("gone");
  expect(third?.changed).toBeUndefined();
  expect(wire.requests("folders.read").map((row) => row.params)).toEqual(
    expect.arrayContaining([
      { path: "f", view: "v" },
      { path: "f", view: "shell" },
    ]),
  );
  expect(wire.requests("folders.read")).toHaveLength(2);
});

test("read a partial note exactly, and do not hash masked words", async () => {
  const wire = wireFor("prefix 선택 suffix");
  await mount({}, wire);
  const partial: Quote = {
    ...quotes()[0]!,
    source: { kind: "note", root: "vault", path: "a.md", from: 1, to: 1, startColumn: 7, endColumn: 9 },
    text: "선택",
    hash: await hashOf("선택"),
  };
  const [same, unknown] = await checkQuotes(wire.client, [
    partial,
    { ...partial, masked: 1, hash: undefined, changed: "unknown" },
  ]);
  expect(same?.changed).toBeUndefined();
  expect(unknown?.changed).toBe("unknown");
  expect(wire.requests("notes.read")).toHaveLength(1);
});
test("a late answer cannot submit changed words or another task", async () => {
  const wire = wireFor();
  delete wire.handlers["folders.read"];
  const chat = await mount({}, wire);
  chat.press();
  await waitFor(() => expect(wire.requests("folders.read")).toHaveLength(1));
  chat.type("새 글");
  await act(async () => wire.reply("folders.read", { text: old }));
  expect(wire.requests("agents.submit")).toHaveLength(0);
  expect(chat.text()).toBe("새 글");
  expect(quotes()).toHaveLength(1);
});
