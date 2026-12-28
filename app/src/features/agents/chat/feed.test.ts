import { act, cleanup, fireEvent, renderHook, waitFor } from "@testing-library/react";
import { ProjectWire } from "../../projects/test-wire";
import { feedOf } from "./feed";
import {
  answerRow,
  answerRows,
  changeVisibility,
  conversation,
  frames,
  listen,
  mountFeed,
  nextFrame,
  openFeed,
  openRow,
  rpcWrapper,
  timelinePage,
  wired,
} from "./testing";
import { useConversation, useEdges, useFeed, useFeedStatus, usePositions, useRow } from "./useFeed";

let visibility: DocumentVisibilityState = "visible";
beforeEach(() => {
  visibility = "visible";
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => visibility);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

async function setVisible(shown: boolean) {
  visibility = shown ? "visible" : "hidden";
  await changeVisibility();
}

test("reads_the_last_page_then_changes", async () => {
  const chat = await mountFeed();
  expect(chat.feed().status().loading).toBe(true);
  await chat.reply(timelinePage([answerRow(1), answerRow(2)], 7, true));
  expect(chat.feed().status()).toEqual({ loading: false, error: null });
  expect(chat.feed().edges()).toEqual({ older: true, newer: false });
  await act(async () => chat.notice(9));
  await chat.asked(2);
  expect(chat.params()).toEqual([{ id: "a" }, { id: "a", afterChange: 7, limit: 200 }]);
  await chat.reply(timelinePage([answerRow(3)], 8, true));
  await chat.asked(3);
  expect(chat.params()[2]).toEqual({ id: "a", afterChange: 8, limit: 200 });
  await chat.reply(timelinePage([answerRow(4)], 9));
  expect(chat.texts()).toEqual(["r1", "r2", "r3", "r4"]);
});

test("live_text_during_a_read_is_kept", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([openRow(1, "ab", 2)], 7));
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
  await nextFrame();
  expect(chat.texts()).toEqual(["ab"]);
  await chat.reply(timelinePage([openRow(1, "abcd", 4)], 8));
  expect(chat.texts()).toEqual(["abcdef"]);
});

test("a_new_daemon_replaces_open_rows", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([answerRow(1), openRow(2, "old", 9)], 7));
  await chat.reconnect();
  await chat.asked(2);
  expect(chat.params()[1]).toEqual({ id: "a", afterChange: 7, limit: 200 });
  await chat.reply(timelinePage([], 7));
  await chat.asked(3);
  expect(chat.params()[2]).toEqual({ id: "a", before: 3, limit: 1 });
  await chat.reply(timelinePage([openRow(2, "new", 1)], 7, true));
  expect(chat.texts()).toEqual(["r1", "new"]);
  expect(chat.feed().edges().older).toBe(false);
  await act(async () => chat.notice(7, [{ position: 2, part: 2, text: "er" }]));
  await nextFrame();
  expect(chat.texts()).toEqual(["r1", "newer"]);
});

test("a_hidden_window_reads_nothing", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([answerRow(1)], 7));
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
  await chat.reply(timelinePage([answerRow(2)], 12));
  expect(chat.texts()).toEqual(["r1", "r2"]);
  expect(chat.params()).toHaveLength(2);
});

test("another_task_starts_over", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([answerRow(5)], 7, true));
  let found: Promise<boolean> | undefined;
  await act(async () => {
    found = chat.feed().show(1);
  });
  await chat.asked(2);
  const late = chat.wire.request("agents.timeline", 1);
  await act(async () => chat.view.rerender({ id: "b" }));
  expect(chat.feed().positions()).toEqual([]);
  expect(chat.feed().status().loading).toBe(true);
  await chat.asked(3);
  await act(async () => chat.wire.deliver({ type: "response", id: late.id, result: timelinePage([answerRow(1)], 9) }));
  expect(await found).toBe(false);
  expect(chat.feed().positions()).toEqual([]);
  await chat.reply(timelinePage([answerRow(2)], 3));
  expect(chat.texts()).toEqual(["r2"]);
  await act(async () => chat.notice(20));
  expect(chat.params().slice(2)).toEqual([{ id: "b" }]);
});

test("one_read_at_a_time", async () => {
  const chat = await mountFeed();
  await act(async () => {
    for (let change = 8; change < 18; change++) chat.notice(change);
  });
  await chat.reply(timelinePage([answerRow(1)], 7));
  await chat.asked(2);
  await act(async () => {
    for (let change = 8; change < 18; change++) chat.notice(change);
  });
  expect(chat.params()).toHaveLength(2);
  await chat.reply(timelinePage([answerRow(2)], 17));
  expect(chat.params()).toHaveLength(2);
});

test("notices_in_one_frame_are_applied_once", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([openRow(1, "", 0)], 7));
  const told = listen(chat.feed(), 1);
  await act(async () => {
    [..."abcdef"].forEach((text, index) => chat.notice(7, [{ position: 1, part: index + 1, text }]));
    expect(told).not.toHaveBeenCalled();
  });
  await nextFrame();
  expect(told).toHaveBeenCalledTimes(1);
  expect(chat.texts()).toEqual(["abcdef"]);
});

test("while_someone_types_pieces_wait_and_the_end_of_the_answer_does_not", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([openRow(1, "a", 1)], 7));
  const told = listen(chat.feed(), 1);
  // The letter was typed just now, however long the test takes.
  vi.spyOn(performance, "now").mockReturnValue(performance.now());
  fireEvent.input(document.body);
  await act(async () => chat.notice(7, [{ position: 1, part: 2, text: "b" }]));
  await frames(3);
  expect(told).not.toHaveBeenCalled();
  await act(async () => chat.notice(8));
  await chat.asked(2);
  await chat.reply(timelinePage([answerRow(1)], 8));
  expect(told).toHaveBeenCalledTimes(1);
  expect(chat.texts()).toEqual(["r1"]);
});

test("a missed piece reads that row again, and a notice of another conversation is dropped", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([openRow(1, "a", 1), openRow(2, "x", 1)], 7));
  await act(async () => chat.notice(30, [{ position: 2, part: 2, text: "!" }], 0, "other"));
  await act(async () => chat.notice(7, [{ position: 1, part: 3, text: "c" }]));
  await nextFrame();
  await chat.asked(2);
  expect(chat.params()[1]).toEqual({ id: "a", before: 2, limit: 1 });
  await chat.reply(timelinePage([openRow(1, "abc", 3)], 7));
  expect(chat.texts()).toEqual(["abc", "x"]);
});

test("a lower change number starts over with the last page", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([answerRow(1), answerRow(2)], 7));
  await act(async () => chat.notice(9));
  await chat.asked(2);
  await chat.reply(timelinePage([], 3));
  await chat.asked(3);
  expect(chat.params()[2]).toEqual({ id: "a" });
  await chat.reply(timelinePage([answerRow(1)], 3));
  expect(chat.texts()).toEqual(["r1"]);
});

test("an_older_row_is_loaded_by_its_place", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(401, 500), 7, true));
  let found: Promise<boolean> | undefined;
  await act(async () => {
    found = chat.feed().show(151);
  });
  for (const [index, from] of [301, 201, 101].entries()) {
    await chat.asked(index + 2);
    expect(chat.params()[index + 1]).toEqual({ id: "a", before: from + 100, limit: 100 });
    await chat.reply(timelinePage(answerRows(from, from + 99), 7, true));
  }
  expect(await found).toBe(true);
  expect(chat.feed().positions()).toEqual(answerRows(101, 500).map((item) => item.position));
  expect(await chat.feed().show(300)).toBe(true);
  expect(chat.params()).toHaveLength(4);
  await act(async () => {
    found = chat.feed().show(0);
  });
  await chat.asked(5);
  await chat.reply(timelinePage(answerRows(1, 100), 7));
  expect(await found).toBe(false);
});

test("older rows are read on request and kept while the reader looks above", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(101, 400), 7, true));
  await act(async () => {
    chat.feed().place(101);
    chat.feed().loadOlder();
    chat.feed().loadOlder();
  });
  await chat.asked(2);
  expect(chat.params()[1]).toEqual({ id: "a", before: 101, limit: 100 });
  await chat.reply(timelinePage(answerRows(1, 100), 7));
  await act(async () => chat.notice(8));
  await chat.asked(3);
  await chat.reply(timelinePage([answerRow(401)], 8));
  expect(chat.feed().positions()).toHaveLength(401);
  expect(chat.feed().edges().older).toBe(false);
});

test("following the end keeps the last 300 rows", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(1, 100), 7));
  await act(async () => chat.notice(8));
  await chat.asked(2);
  await chat.reply(timelinePage(answerRows(101, 350), 8));
  expect(chat.feed().positions()).toHaveLength(300);
  expect(chat.feed().positions()[0]).toBe(51);
  expect(chat.feed().edges().older).toBe(true);
});

test("changes of more than one page are trimmed at the end", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(1, 100), 7));
  await act(async () => chat.notice(9));
  await chat.asked(2);
  await chat.reply(timelinePage(answerRows(101, 300), 8, true));
  await chat.asked(3);
  await chat.reply(timelinePage(answerRows(301, 350), 9));
  expect(chat.feed().positions()).toEqual(answerRows(51, 350).map((item) => item.position));
});

test("the conversation is read after the subscription, and again once for a newer head", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([answerRow(1)], 7));
  await chat.stated(1);
  await chat.state({ id: "a", head: 2 });
  await waitFor(() => expect(chat.feed().conversation()?.head).toBe(2));
  await act(async () => chat.notice(7, [], 2));
  expect(chat.states()).toHaveLength(1);
  await act(async () => {
    for (let count = 0; count < 10; count++) chat.notice(7, [], 3);
  });
  expect(chat.states()).toHaveLength(2);
  expect(chat.states()[1]?.params).toEqual({ id: "a" });
});

test("a failed read is shown and retry reads again", async () => {
  const chat = await mountFeed();
  await act(async () => chat.wire.fail("agents.timeline"));
  await waitFor(() => expect(chat.feed().status().error?.code).toBe("internal"));
  expect(chat.feed().status().loading).toBe(false);
  await act(async () => chat.feed().retry());
  await chat.asked(2);
  await chat.reply(timelinePage([answerRow(1)], 1));
  expect(chat.feed().status().error).toBeNull();
  expect(chat.texts()).toEqual(["r1"]);
});

test("a failed page of changes leaves no gap", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([answerRow(1)], 7));
  await act(async () => chat.notice(9));
  await chat.asked(2);
  await chat.reply(timelinePage([answerRow(3)], 8, true));
  await chat.asked(3);
  await act(async () => chat.wire.fail("agents.timeline"));
  await waitFor(() => expect(chat.feed().status().error?.code).toBe("internal"));
  expect(chat.texts()).toEqual(["r1"]);
  await act(async () => chat.feed().retry());
  await chat.asked(4);
  expect(chat.params()[3]).toEqual({ id: "a", afterChange: 7, limit: 200 });
});

test("a failed sync stays owed and its error stays until it succeeds", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(101, 102), 7, true));
  await act(async () => chat.notice(8));
  await chat.asked(2);
  await chat.reply(timelinePage([openRow(103, "old", 9)], 8));
  await chat.reconnect();
  await chat.asked(3);
  await act(async () => chat.wire.fail("agents.timeline"));
  await waitFor(() => expect(chat.feed().status().error?.code).toBe("internal"));
  // Another read that succeeds says nothing about the newest rows.
  await act(async () => chat.feed().loadOlder());
  await chat.asked(4);
  await chat.reply(timelinePage(answerRows(1, 100), 8));
  expect(chat.feed().status().error?.code).toBe("internal");
  // A notice with nothing new still runs the whole sync: the open row is read again.
  await act(async () => chat.notice(8));
  await chat.asked(5);
  await chat.reply(timelinePage([], 8));
  await chat.asked(6);
  expect(chat.params()[5]).toEqual({ id: "a", before: 104, limit: 1 });
  await chat.reply(timelinePage([openRow(103, "new", 1)], 8, true));
  expect(chat.feed().status().error).toBeNull();
  expect(chat.texts().at(-1)).toBe("new");
});

test("an earlier sync does not settle a later one that fails", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([answerRow(1)], 7));
  await chat.reconnect();
  await chat.asked(2);
  await act(async () => chat.feed().retry());
  await chat.reply(timelinePage([], 7));
  await chat.asked(3);
  await act(async () => chat.wire.fail("agents.timeline"));
  await act(async () => chat.notice(7));
  await chat.asked(4);
});

test("a place newer than the last row is read once before show answers", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([answerRow(1)], 7));
  let found: Promise<boolean> | undefined;
  await act(async () => {
    found = chat.feed().show(2);
  });
  await chat.asked(2);
  expect(chat.params()[1]).toEqual({ id: "a", afterChange: 7, limit: 200 });
  await chat.reply(timelinePage([answerRow(2)], 8));
  expect(await found).toBe(true);
  await act(async () => {
    found = chat.feed().show(5);
  });
  await chat.asked(3);
  await chat.reply(timelinePage([], 8));
  expect(await found).toBe(false);
  expect(chat.params()).toHaveLength(3);
});

test("a state read lost with the connection is not an error", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([answerRow(1)], 7));
  await chat.stated(1);
  await act(async () => chat.wire.close());
  await act(async () => chat.feed().retry());
  expect(chat.feed().status().error).toBeNull();
});

test("one_piece_tells_one_row", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([...answerRows(1, 99), openRow(100, "a", 1)], 7));
  const one = listen(chat.feed(), 100);
  const others = answerRows(1, 99).map((item) => listen(chat.feed(), item.position));
  const list = listen(chat.feed(), "rows");
  const state = listen(chat.feed(), "conversation");
  const positions = chat.feed().positions();
  await act(async () => chat.notice(7, [{ position: 100, part: 2, text: "b" }]));
  await nextFrame();
  expect(one).toHaveBeenCalledTimes(1);
  expect(list).not.toHaveBeenCalled();
  expect(state).not.toHaveBeenCalled();
  for (const other of others) expect(other).not.toHaveBeenCalled();
  expect(chat.feed().positions()).toBe(positions);
});

test("another_tasks_notice_does_nothing", async () => {
  const chat = await mountFeed();
  await openFeed(chat.wire, "a", [answerRow(1)]);
  const told = ([1, "rows", "conversation", "status", "delivered"] as const).map((what) => listen(chat.feed(), what));
  const sent = chat.wire.sent.length;
  await act(async () => {
    for (let count = 2; count < 12; count++) chat.notice(count, [{ position: 1, part: 1, text: "x" }], count, "other");
  });
  await nextFrame();
  expect(chat.wire.sent).toHaveLength(sent);
  for (const each of told) expect(each).not.toHaveBeenCalled();
});

test("an_older_conversation_answer_is_dropped", async () => {
  const chat = await mountFeed();
  await openFeed(chat.wire, "a", [answerRow(1)], { head: 7 });
  await act(async () => chat.notice(1, [], 8));
  await chat.state(conversation({ head: 6, tool: "late" }));
  expect(chat.feed().conversation()).toMatchObject({ head: 7, tool: "claude" });
  await act(async () => chat.feed().accept(conversation({ head: 6, tool: "late" })));
  expect(chat.feed().conversation()?.head).toBe(7);
  await act(async () => chat.feed().accept(conversation({ head: 9 })));
  expect(chat.feed().conversation()?.head).toBe(9);
  // A database that went back answers lower after the connection is back.
  await chat.reconnect();
  await chat.stated(3);
  await chat.state(conversation({ head: 3 }));
  expect(chat.feed().conversation()?.head).toBe(3);
});

test("an_equal_answer_tells_nobody", async () => {
  const wire = new ProjectWire();
  let draws = 0;
  const view = renderHook(
    () => {
      draws++;
      return useConversation(useFeed("a"), (now) => now.chosen);
    },
    { wrapper: rpcWrapper(wire) },
  );
  const chat = wired(wire);
  await openFeed(wire, "a", [], { chosen: { model: "m" } });
  const feed = feedOf(wire.client, "a");
  const told = listen(feed, "conversation");
  const whole = feed.conversation();
  const chosen = view.result.current;
  await chat.reconnect();
  await chat.stated(2);
  // The connection draws the component too: only what the answers do is counted.
  const before = draws;
  await chat.state(conversation({ chosen: { model: "m" } }));
  expect(told).not.toHaveBeenCalled();
  expect(feed.conversation()).toBe(whole);
  // Something else changed: the part that did not stays the same object.
  await act(async () => chat.notice(1, [], 2));
  await chat.state(conversation({ head: 2, chosen: { model: "m" } }));
  expect(told).toHaveBeenCalledTimes(1);
  expect(view.result.current).toBe(chosen);
  expect(draws).toBe(before);
});

test("the hooks give what is held and follow it", async () => {
  const wire = new ProjectWire();
  const view = renderHook(
    () => {
      const feed = useFeed("a");
      return {
        positions: usePositions(feed),
        first: useRow(feed, 1),
        state: useConversation(feed),
        edges: useEdges(feed),
        status: useFeedStatus(feed),
      };
    },
    { wrapper: rpcWrapper(wire) },
  );
  expect(view.result.current).toMatchObject({ positions: [], first: undefined, status: { loading: true } });
  await openFeed(wire, "a", [answerRow(1)]);
  expect(view.result.current).toMatchObject({
    positions: [1],
    first: { position: 1 },
    state: { id: "a" },
    edges: { older: false, newer: false },
    status: { loading: false, error: null },
  });
});

test("a read of one row says whether it was read, and takes back its own error", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(1, 3), 7));
  const reread = async (answer: () => Promise<unknown>) => {
    const count = chat.reads().length;
    let read: Promise<boolean> | undefined;
    await act(async () => {
      read = chat.feed().reread(2);
    });
    await chat.asked(count + 1);
    await answer();
    return read;
  };
  expect(await reread(() => act(async () => chat.wire.fail("agents.timeline")))).toBe(false);
  expect(chat.feed().status().error?.code).toBe("internal");
  expect(await reread(() => chat.reply(timelinePage([answerRow(2)], 7, true)))).toBe(true);
  expect(chat.feed().status().error).toBeNull();
  // The error of another read stays.
  await act(async () => chat.notice(8));
  await chat.asked(4);
  await act(async () => chat.wire.fail("agents.timeline"));
  await reread(() => chat.reply(timelinePage([answerRow(2)], 7, true)));
  expect(chat.feed().status().error?.code).toBe("internal");
});

test("a row that did not change keeps its body object", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([answerRow(1), openRow(2, "a", 1)], 7));
  const { body } = chat.feed().row(1)!;
  await act(async () => chat.notice(8, [{ position: 2, part: 2, text: "b" }]));
  await chat.asked(2);
  await chat.reply(timelinePage([answerRow(1), openRow(2, "ab", 2)], 8));
  await chat.reconnect();
  await chat.asked(3);
  await chat.reply(timelinePage([], 3));
  await chat.asked(4);
  await chat.reply(timelinePage([answerRow(1), answerRow(2)], 3));
  expect(chat.feed().row(1)?.body).toBe(body);
});

test("the last row is known also while the window lacks the end", async () => {
  const chat = await mountFeed();
  expect(chat.feed().last()).toBe(0);
  await chat.reply(timelinePage(answerRows(901, 1000), 7, true));
  expect(chat.feed().last()).toBe(1000);
  await act(async () => void chat.feed().show(50));
  await chat.reply(timelinePage(answerRows(1, 100), 7));
  expect(chat.feed().edges().newer).toBe(true);
  expect(chat.feed().last()).toBe(1000);
  const told = listen(chat.feed(), "rows");
  await act(async () => chat.notice(8));
  await chat.asked(3);
  await chat.reply(timelinePage([answerRow(1001)], 8));
  expect(chat.feed().positions().at(-1)).toBe(100);
  expect(chat.feed().last()).toBe(1001);
  expect(told).toHaveBeenCalledTimes(1);
});

test("the last row of a restored store is the one it has now", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(1, 20), 7));
  await act(async () => chat.notice(8));
  await chat.asked(2);
  await chat.reply(timelinePage([], 3));
  await chat.asked(3);
  await chat.reply(timelinePage(answerRows(1, 5), 3));
  expect(chat.feed().last()).toBe(5);
});

test("the open rows are told as rows, a piece of their text is not", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([answerRow(1), openRow(2, "a", 1)], 7));
  const open = chat.feed().open();
  expect(open).toEqual([2]);
  const told = listen(chat.feed(), "rows");
  await act(async () => chat.notice(7, [{ position: 2, part: 2, text: "b" }]));
  await nextFrame();
  expect(chat.feed().open()).toBe(open);
  expect(told).not.toHaveBeenCalled();
  await act(async () => chat.notice(8));
  await chat.asked(2);
  await chat.reply(timelinePage([answerRow(2)], 8));
  expect(chat.feed().open()).toEqual([]);
  expect(told).toHaveBeenCalledTimes(1);
});

test("the state can be asked for anew, and what was on its way before is not taken for the answer", async () => {
  const chat = await mountFeed();
  await chat.stated(1);
  const answers: boolean[] = [];
  const ask = () =>
    act(
      async () =>
        void chat
          .feed()
          .restate()
          .then((read) => answers.push(read)),
    );
  await ask();
  await chat.state(conversation({ requests: [3] }));
  // The first one was asked for before.
  expect(answers).toEqual([]);
  await chat.stated(2);
  await chat.reconnect();
  await chat.stated(3);
  expect(answers).toEqual([]);
  await chat.state(conversation({ requests: [7] }));
  expect(answers).toEqual([true]);
  expect(chat.feed().conversation()?.requests).toEqual([7]);
  await ask();
  await chat.stated(4);
  await setVisible(false);
  expect(answers).toEqual([true, false]);
  await ask();
  expect(answers).toEqual([true, false, false]);
});
