import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { Composer } from "../chat/Composer";
import { feedOf } from "../chat/feed";
import { partsOf, useParts } from "../chat/parts/parts";
import { forgetWindow } from "../chat/submission";
import { TaskFilesContext } from "../chat/taskFiles";
import { button, mount, turn } from "../chat/test-composer";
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
      <TaskFilesContext.Provider value={{ inside: (p) => p, open }}>
        <Composer task={chatTask("c")} feed={feedOf(chat.wire.client, "c")} />
      </TaskFilesContext.Provider>
    </RpcProvider>,
  );
  chat.press();
  fireEvent.click(await screen.findByRole("button", { name: "지금 내용으로 다시 고르기" }));
  expect(open).toHaveBeenCalledWith("f", 10);
  expect(screen.getByText("바뀜")).toBeVisible();
  await act(async () => {
    await addQuote(chat.wire.client, chatTask("c"), { source: { ...source, from: 11, to: 15 }, raw: selected });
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
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "중단하고 보내기" }));
  }
  await screen.findByRole("dialog", { name: title });
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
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
