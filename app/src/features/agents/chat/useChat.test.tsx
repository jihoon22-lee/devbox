import { act, cleanup, fireEvent, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import type { ChatTimeline, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { useChat } from "./useChat";

let visibility: DocumentVisibilityState = "visible";
beforeEach(() => {
  visibility = "visible";
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => visibility);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const row = (position: number, over: Partial<TimelineItem> = {}): TimelineItem => ({
  position,
  atMs: position,
  turn: null,
  open: false,
  body: { kind: "answer", text: `r${position}`, questions: [] },
  part: 0,
  shown: null,
  ...over,
});
const open = (position: number, text: string, part: number) =>
  row(position, { open: true, part, body: { kind: "answer", text, questions: [] } });
const page = (items: TimelineItem[], change: number, more = false): ChatTimeline => ({ items, change, more });
const rows = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => row(from + i));

async function mount(atEnd = true) {
  const wire = new ProjectWire();
  const follow = { current: atEnd };
  let renders = 0;
  const view = renderHook(
    ({ id }) => {
      renders++;
      return useChat(id, follow);
    },
    {
      initialProps: { id: "a" },
      wrapper: ({ children }: { children: ReactNode }) => <RpcProvider client={wire.client}>{children}</RpcProvider>,
    },
  );
  const reads = () => wire.requests("agents.timeline");
  const params = () => reads().map((request) => request.params);
  const asked = (count: number) => waitFor(() => expect(reads()).toHaveLength(count));
  const reply = (result: ChatTimeline) => act(async () => wire.reply("agents.timeline", result));
  const notice = (
    change: number,
    live: { position: number; part: number; text: string }[] = [],
    head = 0,
    id = "a",
  ) => {
    const sub = wire.sent.filter((m) => m.topic === "agents.timeline_changed").at(-1)!;
    wire.deliver({
      type: "event",
      subId: sub.id,
      rev: "2",
      payload: { id, change, head, live },
    });
  };
  const texts = () => view.result.current.items.map((item) => (item.body.kind === "answer" ? item.body.text : ""));
  await asked(1);
  return { wire, view, follow, params, asked, reply, notice, texts, renders: () => renders };
}
const frame = () => act(() => new Promise<void>((done) => requestAnimationFrame(() => done())));
async function setVisible(shown: boolean) {
  await act(async () => {
    visibility = shown ? "visible" : "hidden";
    fireEvent(document, new Event("visibilitychange"));
  });
}

test("reads_the_last_page_then_changes", async () => {
  const chat = await mount();
  expect(chat.view.result.current.loading).toBe(true);
  await chat.reply(page([row(1), row(2)], 7, true));
  expect(chat.view.result.current).toMatchObject({ loading: false, hasOlder: true, error: null });
  await act(async () => chat.notice(9));
  await chat.asked(2);
  expect(chat.params()).toEqual([{ id: "a" }, { id: "a", afterChange: 7, limit: 200 }]);
  await chat.reply(page([row(3)], 8, true));
  await chat.asked(3);
  expect(chat.params()[2]).toEqual({ id: "a", afterChange: 8, limit: 200 });
  await chat.reply(page([row(4)], 9));
  expect(chat.texts()).toEqual(["r1", "r2", "r3", "r4"]);
});

test("live_text_during_a_read_is_kept", async () => {
  const chat = await mount();
  await chat.reply(page([open(1, "ab", 2)], 7));
  await act(async () => chat.notice(8));
  await chat.asked(2);
  await act(async () => {
    chat.notice(8, [
      { position: 1, part: 3, text: "c" },
      { position: 1, part: 4, text: "d" },
    ]);
    chat.notice(8, [
      { position: 1, part: 5, text: "e" },
      { position: 1, part: 6, text: "f" },
    ]);
  });
  await frame();
  expect(chat.texts()).toEqual(["ab"]);
  await chat.reply(page([open(1, "abcd", 4)], 8));
  expect(chat.texts()).toEqual(["abcdef"]);
});

test("a_new_daemon_replaces_open_rows", async () => {
  const chat = await mount();
  await chat.reply(page([row(1), open(2, "old", 9)], 7));
  await act(async () => chat.wire.close());
  await act(async () => chat.wire.connect());
  await chat.asked(2);
  expect(chat.params()[1]).toEqual({ id: "a", afterChange: 7, limit: 200 });
  await chat.reply(page([], 7));
  await chat.asked(3);
  expect(chat.params()[2]).toEqual({ id: "a", before: 3, limit: 1 });
  await chat.reply(page([open(2, "new", 1)], 7, true));
  expect(chat.texts()).toEqual(["r1", "new"]);
  expect(chat.view.result.current.hasOlder).toBe(false);
  await act(async () => chat.notice(7, [{ position: 2, part: 2, text: "er" }]));
  await frame();
  expect(chat.texts()).toEqual(["r1", "newer"]);
});

test("a_hidden_window_reads_nothing", async () => {
  const chat = await mount();
  await chat.reply(page([row(1)], 7));
  await setVisible(false);
  const sent = chat.wire.sent.filter((m) => m.type === "request").length;
  await act(async () => {
    for (let change = 8; change < 13; change++) chat.notice(change, [], change);
  });
  expect(chat.wire.sent.filter((m) => m.type === "request")).toHaveLength(sent);
  expect(chat.texts()).toEqual(["r1"]);
  await setVisible(true);
  await chat.asked(2);
  expect(chat.params()[1]).toEqual({ id: "a", afterChange: 7, limit: 200 });
  await chat.reply(page([row(2)], 12));
  expect(chat.texts()).toEqual(["r1", "r2"]);
  expect(chat.params()).toHaveLength(2);
});

test("another_task_starts_over", async () => {
  const chat = await mount();
  await chat.reply(page([row(5)], 7, true));
  let found: Promise<boolean> | undefined;
  await act(async () => {
    found = chat.view.result.current.load(1);
  });
  await chat.asked(2);
  const late = chat.wire.request("agents.timeline", 1);
  await act(async () => chat.view.rerender({ id: "b" }));
  expect(chat.view.result.current.items).toEqual([]);
  expect(chat.view.result.current.loading).toBe(true);
  await chat.asked(3);
  await act(async () => chat.wire.deliver({ type: "response", id: late.id, result: page([row(1)], 9) }));
  expect(await found).toBe(false);
  expect(chat.view.result.current.items).toEqual([]);
  await chat.reply(page([row(2)], 3));
  expect(chat.texts()).toEqual(["r2"]);
  await act(async () => chat.notice(20));
  expect(chat.params().slice(2)).toEqual([{ id: "b" }]);
});

test("one_read_at_a_time", async () => {
  const chat = await mount();
  await act(async () => {
    for (let change = 8; change < 18; change++) chat.notice(change);
  });
  await chat.reply(page([row(1)], 7));
  await chat.asked(2);
  await act(async () => {
    for (let change = 8; change < 18; change++) chat.notice(change);
  });
  expect(chat.params()).toHaveLength(2);
  await chat.reply(page([row(2)], 17));
  expect(chat.params()).toHaveLength(2);
});

test("notices_in_one_frame_are_applied_once", async () => {
  const chat = await mount();
  await chat.reply(page([open(1, "", 0)], 7));
  const before = chat.renders();
  await act(async () => {
    [..."abcdef"].forEach((text, index) => chat.notice(7, [{ position: 1, part: index + 1, text }]));
  });
  expect(chat.renders()).toBe(before);
  await frame();
  expect(chat.renders()).toBe(before + 1);
  expect(chat.texts()).toEqual(["abcdef"]);
});

test("a missed piece reads that row again, and a notice of another conversation is dropped", async () => {
  const chat = await mount();
  await chat.reply(page([open(1, "a", 1), open(2, "x", 1)], 7));
  await act(async () => chat.notice(30, [{ position: 2, part: 2, text: "!" }], 0, "other"));
  await act(async () => chat.notice(7, [{ position: 1, part: 3, text: "c" }]));
  await frame();
  await chat.asked(2);
  expect(chat.params()[1]).toEqual({ id: "a", before: 2, limit: 1 });
  await chat.reply(page([open(1, "abc", 3)], 7));
  expect(chat.texts()).toEqual(["abc", "x"]);
});

test("a lower change number starts over with the last page", async () => {
  const chat = await mount();
  await chat.reply(page([row(1), row(2)], 7));
  await act(async () => chat.notice(9));
  await chat.asked(2);
  await chat.reply(page([], 3));
  await chat.asked(3);
  expect(chat.params()[2]).toEqual({ id: "a" });
  await chat.reply(page([row(1)], 3));
  expect(chat.texts()).toEqual(["r1"]);
});

test("an_older_row_is_loaded_by_its_place", async () => {
  const chat = await mount();
  await chat.reply(page(rows(401, 500), 7, true));
  let found: Promise<boolean> | undefined;
  await act(async () => {
    found = chat.view.result.current.load(151);
  });
  for (const [index, from] of [301, 201, 101].entries()) {
    await chat.asked(index + 2);
    expect(chat.params()[index + 1]).toEqual({ id: "a", before: from + 100, limit: 100 });
    await chat.reply(page(rows(from, from + 99), 7, true));
  }
  expect(await found).toBe(true);
  expect(chat.view.result.current.items.map((item) => item.position)).toEqual(
    rows(101, 500).map((item) => item.position),
  );
  expect(await chat.view.result.current.load(300)).toBe(true);
  expect(chat.params()).toHaveLength(4);
  await act(async () => {
    found = chat.view.result.current.load(0);
  });
  await chat.asked(5);
  await chat.reply(page(rows(1, 100), 7));
  expect(await found).toBe(false);
});

test("older rows are read on request and kept while the reader looks above", async () => {
  const chat = await mount(false);
  await chat.reply(page(rows(101, 400), 7, true));
  await act(async () => {
    chat.view.result.current.loadOlder();
    chat.view.result.current.loadOlder();
  });
  await chat.asked(2);
  expect(chat.params()[1]).toEqual({ id: "a", before: 101, limit: 100 });
  await chat.reply(page(rows(1, 100), 7));
  await act(async () => chat.notice(8));
  await chat.asked(3);
  await chat.reply(page([row(401)], 8));
  expect(chat.view.result.current.items).toHaveLength(401);
  expect(chat.view.result.current.hasOlder).toBe(false);
});

test("following the end keeps the last 300 rows", async () => {
  const chat = await mount();
  await chat.reply(page(rows(1, 100), 7));
  await act(async () => chat.notice(8));
  await chat.asked(2);
  await chat.reply(page(rows(101, 350), 8));
  const view = chat.view.result.current;
  expect(view.items).toHaveLength(300);
  expect(view.items[0]?.position).toBe(51);
  expect(view.hasOlder).toBe(true);
});

test("the conversation is read after the subscription, and again once for a newer head", async () => {
  const chat = await mount();
  await chat.reply(page([row(1)], 7));
  const reads = () => chat.wire.requests("agents.conversation");
  await waitFor(() => expect(reads()).toHaveLength(1));
  await act(async () => chat.wire.reply("agents.conversation", { id: "a", head: 2 }));
  await waitFor(() => expect(chat.view.result.current.conversation?.head).toBe(2));
  await act(async () => chat.notice(7, [], 2));
  expect(reads()).toHaveLength(1);
  await act(async () => {
    for (let count = 0; count < 10; count++) chat.notice(7, [], 3);
  });
  expect(reads()).toHaveLength(2);
  expect(reads()[1]?.params).toEqual({ id: "a" });
});

test("a failed read is shown and retry reads again", async () => {
  const chat = await mount();
  await act(async () => chat.wire.fail("agents.timeline"));
  await waitFor(() => expect(chat.view.result.current.error?.code).toBe("internal"));
  expect(chat.view.result.current.loading).toBe(false);
  await act(async () => chat.view.result.current.retry());
  await chat.asked(2);
  await chat.reply(page([row(1)], 1));
  expect(chat.view.result.current.error).toBeNull();
  expect(chat.texts()).toEqual(["r1"]);
});

test("a task change reads the conversation again, and not while the window is hidden", async () => {
  const chat = await mount();
  await chat.reply(page([row(1)], 7));
  const reads = () => chat.wire.requests("agents.conversation");
  await waitFor(() => expect(reads()).toHaveLength(1));
  await act(async () => chat.wire.reply("agents.conversation", { id: "a", head: 2 }));
  const changed = async (rev: string) => {
    const sub = chat.wire.sent.filter((m) => m.topic === "agents.changed").at(-1)!;
    await act(async () => chat.wire.deliver({ type: "event", subId: sub.id, rev, payload: { id: "a" } }));
  };
  await changed("5");
  expect(reads()).toHaveLength(2);
  await act(async () => chat.wire.reply("agents.conversation", { id: "a", head: 3 }));
  await setVisible(false);
  await changed("6");
  expect(reads()).toHaveLength(2);
});

test("a failed page of changes leaves no gap", async () => {
  const chat = await mount();
  await chat.reply(page([row(1)], 7));
  await act(async () => chat.notice(9));
  await chat.asked(2);
  await chat.reply(page([row(3)], 8, true));
  await chat.asked(3);
  await act(async () => chat.wire.fail("agents.timeline"));
  await waitFor(() => expect(chat.view.result.current.error?.code).toBe("internal"));
  expect(chat.texts()).toEqual(["r1"]);
  await act(async () => chat.view.result.current.retry());
  await chat.asked(4);
  expect(chat.params()[3]).toEqual({ id: "a", afterChange: 7, limit: 200 });
});

test("a failed sync stays owed and its error stays until it succeeds", async () => {
  const chat = await mount();
  await chat.reply(page(rows(101, 102), 7, true));
  await act(async () => chat.notice(8));
  await chat.asked(2);
  await chat.reply(page([open(103, "old", 9)], 8));
  await act(async () => chat.wire.close());
  await act(async () => chat.wire.connect());
  await chat.asked(3);
  await act(async () => chat.wire.fail("agents.timeline"));
  await waitFor(() => expect(chat.view.result.current.error?.code).toBe("internal"));
  // Another read that succeeds says nothing about the newest rows.
  await act(async () => chat.view.result.current.loadOlder());
  await chat.asked(4);
  await chat.reply(page(rows(1, 100), 8));
  expect(chat.view.result.current.error?.code).toBe("internal");
  // A notice with nothing new still runs the whole sync: the open row is read again.
  await act(async () => chat.notice(8));
  await chat.asked(5);
  await chat.reply(page([], 8));
  await chat.asked(6);
  expect(chat.params()[5]).toEqual({ id: "a", before: 104, limit: 1 });
  await chat.reply(page([open(103, "new", 1)], 8, true));
  expect(chat.view.result.current.error).toBeNull();
  expect(chat.texts().at(-1)).toBe("new");
});

test("changes of more than one page are trimmed at the end", async () => {
  const chat = await mount();
  await chat.reply(page(rows(1, 100), 7));
  await act(async () => chat.notice(9));
  await chat.asked(2);
  await chat.reply(page(rows(101, 300), 8, true));
  await chat.asked(3);
  await chat.reply(page(rows(301, 350), 9));
  expect(chat.view.result.current.items.map((item) => item.position)).toEqual(
    rows(51, 350).map((item) => item.position),
  );
});

test("a place newer than the last row is read once before load answers", async () => {
  const chat = await mount();
  await chat.reply(page([row(1)], 7));
  let found: Promise<boolean> | undefined;
  await act(async () => {
    found = chat.view.result.current.load(2);
  });
  await chat.asked(2);
  expect(chat.params()[1]).toEqual({ id: "a", afterChange: 7, limit: 200 });
  await chat.reply(page([row(2)], 8));
  expect(await found).toBe(true);
  await act(async () => {
    found = chat.view.result.current.load(5);
  });
  await chat.asked(3);
  await chat.reply(page([], 8));
  expect(await found).toBe(false);
  expect(chat.params()).toHaveLength(3);
});

test("a state read lost with the connection is not an error", async () => {
  const chat = await mount();
  await chat.reply(page([row(1)], 7));
  const reads = () => chat.wire.requests("agents.conversation");
  await waitFor(() => expect(reads()).toHaveLength(1));
  await act(async () => chat.wire.close());
  await act(async () => chat.view.result.current.retry());
  // The query tells its observers a task later.
  await act(() => new Promise<void>((done) => setTimeout(done, 20)));
  expect(chat.view.result.current.error).toBeNull();
});

const queued = (id: string) => ({
  id,
  content: { type: "text", text: id },
  state: "queued",
  reason: null,
  version: 1,
  atMs: 1,
});
const sentRow = (position: number, instruction: string) =>
  row(position, { body: { kind: "user", text: instruction, instruction } });

async function queue(chat: Awaited<ReturnType<typeof mount>>, ...ids: string[]) {
  const reads = () => chat.wire.requests("agents.conversation");
  const sent = reads().length;
  if (chat.view.result.current.conversation) {
    const sub = chat.wire.sent.filter((m) => m.topic === "agents.changed").at(-1)!;
    await act(async () =>
      chat.wire.deliver({ type: "event", subId: sub.id, rev: String(10 + sent), payload: { id: "a" } }),
    );
    await waitFor(() => expect(reads()).toHaveLength(sent + 1));
  } else await waitFor(() => expect(reads()).toHaveLength(1));
  await act(async () =>
    chat.wire.reply("agents.conversation", { id: "a", head: 1, queue: { items: ids.map(queued) } }),
  );
  await waitFor(() => expect(chat.view.result.current.conversation?.queue.items.map((item) => item.id)).toEqual(ids));
}

test("an instruction gone from the queue is judged by a read that started afterwards", async () => {
  const chat = await mount();
  const gone = (id: string) => chat.view.result.current.gone(id);
  await chat.reply(page([row(1)], 7));
  await queue(chat, "i1", "i2", "i3");
  expect(gone("never")).toBe("unsure");
  await queue(chat, "i3");
  expect(gone("i1")).toBe("reading");
  // Read without a notice.
  await chat.asked(2);
  expect(chat.params()[1]).toEqual({ id: "a", afterChange: 7, limit: 200 });
  await chat.reply(page([sentRow(2, "i2")], 8));
  expect(gone("i1")).toBe("notSent");
  expect(gone("i2")).toBe("sent");

  // A read that was on its way before the answer does not count.
  await act(async () => chat.notice(9));
  await chat.asked(3);
  await queue(chat);
  await chat.reply(page([], 9));
  expect(gone("i3")).toBe("reading");
  await chat.asked(4);
  await chat.reply(page([], 9));
  expect(gone("i3")).toBe("notSent");

  // Read again from the last page: what was seen says nothing any more.
  await act(async () => chat.notice(10));
  await chat.asked(5);
  await chat.reply(page([], 3));
  await chat.asked(6);
  await chat.reply(page([row(1)], 3));
  expect(gone("i1")).toBe("unsure");
  expect(gone("i2")).toBe("unsure");
});

test("a row that was let go still tells that its instruction was sent", async () => {
  const chat = await mount();
  await chat.reply(page([sentRow(1, "i1")], 7));
  await act(async () => chat.notice(8));
  await chat.asked(2);
  await chat.reply(page(rows(2, 350), 8));
  expect(chat.view.result.current.items[0]?.position).toBe(51);
  expect(chat.view.result.current.gone("i1")).toBe("sent");
});

test("an earlier sync does not settle a later one that fails", async () => {
  const chat = await mount();
  await chat.reply(page([row(1)], 7));
  await act(async () => chat.wire.close());
  await act(async () => chat.wire.connect());
  await chat.asked(2);
  await act(async () => chat.view.result.current.retry());
  await chat.reply(page([], 7));
  await chat.asked(3);
  await act(async () => chat.wire.fail("agents.timeline"));
  await act(async () => chat.notice(7));
  await chat.asked(4);
});
