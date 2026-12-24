import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { ProjectWire } from "../../projects/test-wire";
import { feedOf } from "./feed";
import {
  answerRow,
  answerRows,
  conversation,
  heldRows,
  listen,
  mountFeed,
  openFeed,
  rpcWrapper,
  sentRow,
  timelinePage,
  wired,
} from "./testing";
import { useFeed, usePositions } from "./useFeed";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const queued = (id: string) => ({
  id,
  content: { type: "text" as const, text: id },
  state: "queued" as const,
  reason: null,
  version: 1,
  atMs: 1,
});
const listing = (head: number, ...ids: string[]) =>
  conversation({ head, queue: { paused: null, direct: null, items: ids.map(queued) } });

test("a_page_cut_at_its_size_is_filled", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(1, 100), 7));
  // A window that has rows behind it which were not read.
  await act(async () => chat.feed().place(1));
  await act(async () => chat.notice(8));
  await chat.asked(2);
  await chat.reply(timelinePage(answerRows(101, 1100), 8));
  expect(chat.feed().edges().newer).toBe(true);
  expect(chat.feed().positions().at(-1)).toBe(1000);
  const before = chat.feed().positions();
  await act(async () => chat.feed().loadNewer());
  await chat.asked(3);
  expect(chat.params()[2]).toEqual({ id: "a", before: 1101, limit: 100 });
  await chat.reply(timelinePage(answerRows(1050, 1100), 8, true));
  await chat.asked(4);
  expect(chat.params()[3]).toEqual({ id: "a", before: 1050, limit: 100 });
  expect(chat.feed().positions()).toBe(before);
  await act(async () => chat.feed().place(1100));
  await chat.reply(timelinePage(answerRows(950, 1049), 8, true));
  expect(chat.feed().positions().at(-1)).toBe(1100);
  expect(heldRows(chat.feed()).every((item, index) => item.position === chat.feed().positions()[0]! + index)).toBe(
    true,
  );
  expect(chat.feed().edges().newer).toBe(true);
});

test("changes_in_pages_are_put_in_at_once", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([answerRow(100)], 7, true));
  await act(async () => chat.notice(10));
  await chat.asked(2);
  await chat.reply(timelinePage([answerRow(103)], 8, true));
  await chat.asked(3);
  expect(chat.feed().positions()).toEqual([100]);
  await chat.reply(timelinePage([answerRow(101), answerRow(102)], 10));
  expect(chat.feed().positions()).toEqual([100, 101, 102, 103]);
});

test("a_far_row_is_shown_by_a_new_window", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(9901, 10000), 7, true));
  let found: Promise<boolean> | undefined;
  await act(async () => {
    found = chat.feed().show(4000);
  });
  await chat.asked(2);
  expect(chat.params()[1]).toEqual({ id: "a", before: 4051, limit: 100 });
  await chat.reply(timelinePage(answerRows(3951, 4050), 7, true));
  expect(await found).toBe(true);
  expect(chat.feed().positions()).toEqual(answerRows(3951, 4050).map((item) => item.position));
  expect(chat.feed().edges()).toEqual({ older: true, newer: true });
  expect(chat.feed().lastAnswer()).toBeUndefined();
  let done: Promise<void> | undefined;
  await act(async () => {
    done = chat.feed().toEnd();
  });
  await chat.asked(3);
  expect(chat.params()[2]).toEqual({ id: "a" });
  await chat.reply(timelinePage(answerRows(9901, 10000), 9, true));
  await done;
  expect(chat.feed().edges().newer).toBe(false);
  expect(chat.feed().lastAnswer()).toBe(10000);
  await chat.feed().toEnd();
  expect(chat.params()).toHaveLength(3);
});

test("a far row whose page is cut at its size is read on to before the window is replaced", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(901, 1000), 7, true));
  let found: Promise<boolean> | undefined;
  await act(async () => {
    found = chat.feed().show(100);
  });
  await chat.asked(2);
  await chat.reply(timelinePage(answerRows(120, 150), 8, true));
  await chat.asked(3);
  expect(chat.params()[2]).toEqual({ id: "a", before: 120, limit: 100 });
  expect(chat.feed().positions()[0]).toBe(901);
  await chat.reply(timelinePage(answerRows(90, 119), 9, true));
  expect(await found).toBe(true);
  expect(chat.feed().positions()).toEqual(answerRows(90, 150).map((item) => item.position));
  // The number is the first page's, so what changed in between is read again.
  await act(async () => chat.notice(9));
  await chat.asked(4);
  expect(chat.params()[3]).toEqual({ id: "a", afterChange: 8, limit: 200 });
});

test("what_is_far_from_the_reader_goes_first", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(1, 100), 7));
  await act(async () => chat.feed().place(150));
  await act(async () => chat.notice(8));
  await chat.asked(2);
  await chat.reply(timelinePage(answerRows(101, 1100), 8));
  expect(chat.feed().positions()).toHaveLength(1000);
  expect(chat.feed().positions()[0]).toBe(1);
  expect(chat.feed().row(150)).toBeDefined();
  expect(chat.feed().edges()).toEqual({ older: false, newer: true });
});

test("a_returning_tab_draws_at_once", async () => {
  const wire = new ProjectWire();
  const chat = wired(wire);
  const drawn: number[] = [];
  const view = renderHook(
    ({ id }) => {
      const feed = useFeed(id);
      drawn.push(usePositions(feed).length);
      return feed;
    },
    { initialProps: { id: "c1" }, wrapper: rpcWrapper(wire) },
  );
  await openFeed(wire, "c1", answerRows(1, 400));
  expect(view.result.current.positions()).toHaveLength(300);
  await act(async () => view.result.current.place(200));
  await act(async () => view.rerender({ id: "c2" }));
  const reads = chat.reads().length;
  const states = chat.states().length;

  drawn.length = 0;
  await act(async () => view.rerender({ id: "c1" }));
  const back = view.result.current;
  expect(drawn[0]).toBe(300);
  await chat.asked(reads + 1);
  await chat.stated(states + 1);
  expect(chat.params().at(-1)).toEqual({ id: "c1", afterChange: 1, limit: 200 });
  // Too much changed while away: the rows around where the reader was are read anew.
  await chat.reply(timelinePage(answerRows(401, 600), 5, true));
  await chat.asked(reads + 2);
  expect(chat.params().at(-1)).toEqual({ id: "c1", before: 251, limit: 100 });
  await chat.reply(timelinePage(answerRows(151, 250), 9, true));
  expect(back.positions()).toEqual(answerRows(151, 250).map((item) => item.position));
  expect(chat.reads()).toHaveLength(reads + 2);
  expect(chat.states()).toHaveLength(states + 1);

  // Eight conversations are kept: the ninth lets the one left longest ago go.
  for (let number = 2; number <= 8; number++) await act(async () => view.rerender({ id: `c${number}` }));
  expect(feedOf(wire.client, "c1")).toBe(back);
  await act(async () => view.rerender({ id: "c9" }));
  expect(feedOf(wire.client, "c1").positions()).toEqual([]);
});

test("an_older_page_moves_no_number", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(101, 200), 7, true));
  await act(async () => chat.feed().place(101));
  await act(async () => chat.feed().loadOlder());
  await chat.asked(2);
  await chat.reply(timelinePage(answerRows(1, 100), 9));
  await act(async () => chat.notice(9));
  await chat.asked(3);
  expect(chat.params()[2]).toEqual({ id: "a", afterChange: 7, limit: 200 });
});

test("a_restored_store_starts_over", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([sentRow(1, "i1"), answerRow(2)], 7));
  await chat.reconnect();
  await chat.asked(2);
  await chat.reply(timelinePage([], 3));
  await chat.asked(3);
  await chat.reply(timelinePage([answerRow(1)], 3));
  expect(heldRows(chat.feed())).toEqual([answerRow(1)]);
  expect(chat.feed().delivered().size).toBe(0);
});

test("every_row_added_once_is_delivered", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage([sentRow(1, "i1"), sentRow(2, "i2")], 7));
  const told = listen(chat.feed(), "delivered");
  await act(async () => chat.notice(8));
  await chat.asked(2);
  await chat.reply(timelinePage(answerRows(3, 350), 8));
  expect(chat.feed().row(2)).toBeUndefined();
  expect([...chat.feed().delivered()]).toEqual(["i1", "i2"]);
  expect(told).not.toHaveBeenCalled();
});

/** A feed that saw `i1` in the queue, with `i2` to keep a row apart. */
async function listed() {
  const chat = await mountFeed();
  await openFeed(chat.wire, "a", [answerRow(1)], { head: 1, queue: listing(1, "i1").queue });
  let head = 1;
  /** The queue now lists `ids`. */
  const queue = async (...ids: string[]) => {
    const count = chat.states().length;
    await act(async () => chat.notice(1, [], ++head));
    await chat.stated(count + 1);
    await chat.state(listing(head, ...ids));
  };
  return { ...chat, queue, gone: (id: string) => chat.feed().gone(id), told: listen(chat.feed(), "delivered") };
}

describe("what_left_the_queue", () => {
  test("an answer that comes first is judged by a read of changes it asks for", async () => {
    const chat = await listed();
    expect(chat.gone("never")).toBe("unsure");
    await chat.queue();
    expect(chat.gone("i1")).toBe("reading");
    await chat.asked(2);
    expect(chat.params()[1]).toEqual({ id: "a", afterChange: 1, limit: 200 });
    chat.told.mockClear();
    await chat.reply(timelinePage([sentRow(2, "i1")], 2));
    expect(chat.gone("i1")).toBe("sent");
    expect(chat.told).toHaveBeenCalled();
  });

  test("a row that a window without the end lets go still tells that it was sent", async () => {
    const chat = await listed();
    await act(async () => chat.feed().place(1));
    await act(async () => chat.notice(2));
    await chat.asked(2);
    await chat.reply(timelinePage(answerRows(2, 1100), 2));
    await chat.queue();
    await chat.asked(3);
    await chat.reply(timelinePage([sentRow(1101, "i1")], 3));
    expect(chat.feed().row(1101)).toBeUndefined();
    expect(chat.gone("i1")).toBe("sent");
  });

  test("six pages of changes leave it unknown", async () => {
    const chat = await listed();
    await chat.queue();
    await chat.asked(2);
    for (let at = 2; at <= 6; at++) {
      await chat.reply(timelinePage([answerRow(at)], at, true));
      if (at < 6) await chat.asked(at + 1);
    }
    await chat.asked(7);
    expect(chat.params()[6]).toEqual({ id: "a" });
    await chat.reply(timelinePage(answerRows(500, 600), 9, true));
    expect(chat.gone("i1")).toBe("unsure");
  });

  test("an instruction that was taken back is not sent once the read ends without its row", async () => {
    const chat = await listed();
    await chat.queue();
    await chat.asked(2);
    chat.told.mockClear();
    await chat.reply(timelinePage([], 1));
    expect(chat.gone("i1")).toBe("notSent");
    // Nothing new came with the read: the answer changed all the same.
    expect(chat.told).toHaveBeenCalledTimes(1);
  });

  test("later reads that settle nothing tell nobody", async () => {
    const chat = await listed();
    await chat.queue();
    await chat.asked(2);
    chat.told.mockClear();
    await chat.reply(timelinePage([], 1));
    for (let change = 2; change < 6; change++) {
      await act(async () => chat.notice(change));
      await chat.asked(change + 1);
      await chat.reply(timelinePage([], change));
    }
    expect(chat.told).toHaveBeenCalledTimes(1);
    expect(chat.gone("i1")).toBe("notSent");
  });

  test("a read that started before the answer does not count", async () => {
    const chat = await listed();
    await act(async () => chat.notice(2));
    await chat.asked(2);
    await chat.queue();
    await chat.reply(timelinePage([], 2));
    expect(chat.gone("i1")).toBe("reading");
    await chat.asked(3);
    await chat.reply(timelinePage([], 2));
    expect(chat.gone("i1")).toBe("notSent");
  });

  test("an answer asked before rows were read anew is not remembered", async () => {
    const chat = await listed();
    await act(async () => chat.notice(2));
    await chat.asked(2);
    const count = chat.states().length;
    await act(async () => chat.notice(2, [], 2));
    await chat.stated(count + 1);
    await chat.reply(timelinePage([], 0));
    await chat.asked(3);
    await chat.reply(timelinePage([answerRow(1)], 0));
    await chat.state(listing(2, "i1"));
    expect(chat.gone("i1")).toBe("unsure");
    await act(async () => chat.notice(0, [], 3));
    await chat.state(listing(3, "i1"));
    expect(chat.gone("i1")).toBe("reading");
  });
});

describe("the answer to a request was lost", () => {
  test.each(["sent", "unsure"])("a state and rows asked for after that tell: %s", async (fate) => {
    const chat = await listed();
    const count = chat.states().length;
    // This read is on its way as the answer is lost: it may be older than the instruction.
    await act(async () => chat.notice(1, [], 2));
    await chat.stated(count + 1);
    await act(async () => chat.feed().missed("m"));
    expect(chat.gone("m")).toBe("reading");
    await chat.state(listing(2, "i1"));
    await chat.stated(count + 2);
    expect(chat.reads()).toHaveLength(1);
    await chat.state(listing(2, "i1"));
    await chat.asked(2);
    expect(chat.gone("m")).toBe("reading");
    chat.told.mockClear();
    await chat.reply(timelinePage(fate === "sent" ? [sentRow(2, "m")] : [], 2));
    expect(chat.gone("m")).toBe(fate);
    expect(chat.told).toHaveBeenCalledTimes(1);
  });

  test("a window that is opened anew cannot tell before it has the rows", async () => {
    const chat = await mountFeed();
    await chat.state(listing(1));
    expect(chat.feed().gone("m")).toBe("reading");
    await chat.reply(timelinePage([], 1));
    expect(chat.feed().gone("m")).toBe("unsure");
  });

  test("without a connection nothing can be told before it is back", async () => {
    const chat = await listed();
    const count = chat.states().length;
    await act(async () => chat.wire.close());
    await act(async () => chat.feed().missed("m"));
    expect(chat.gone("m")).toBe("reading");
    await act(async () => chat.wire.connect());
    await chat.asked(2);
    await chat.reply(timelinePage([], 1));
    expect(chat.gone("m")).toBe("reading");
    await waitFor(() => expect(chat.states().length).toBeGreaterThan(count));
    await chat.state(listing(1, "i1"));
    // Those rows were asked for before the state.
    expect(chat.gone("m")).toBe("reading");
    await chat.asked(3);
    await chat.reply(timelinePage([], 1));
    expect(chat.gone("m")).toBe("unsure");
  });
});

test("reading_newer_never_goes_backwards", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(901, 1000), 7, true));
  await act(async () => void chat.feed().show(50));
  await chat.asked(2);
  await chat.reply(timelinePage(answerRows(1, 100), 7));
  expect(chat.feed().positions().at(-1)).toBe(100);
  expect(chat.feed().edges().newer).toBe(true);
  await act(async () => {
    chat.feed().loadNewer();
    chat.feed().loadNewer();
  });
  await chat.asked(3);
  expect(chat.params()[2]).toEqual({ id: "a", before: 201, limit: 100 });
  await chat.reply(timelinePage(answerRows(31, 130), 7, true));
  expect(chat.feed().positions()).toEqual(answerRows(1, 130).map((item) => item.position));
  expect(chat.feed().edges().newer).toBe(false);
  expect(chat.params()).toHaveLength(3);
});

test("one_row_is_read_again", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(1, 9), 7));
  let done = false;
  await act(async () => {
    void chat
      .feed()
      .reread(7)
      .then(() => {
        done = true;
      });
  });
  await chat.asked(2);
  expect(chat.params()[1]).toEqual({ id: "a", before: 8, limit: 1 });
  expect(done).toBe(false);
  await chat.reply(timelinePage([answerRow(7, { part: 1 })], 7, true));
  expect(chat.feed().row(7)?.part).toBe(1);
  expect(done).toBe(true);

  done = false;
  await act(async () => chat.wire.close());
  await act(async () => {
    void chat
      .feed()
      .reread(7)
      .then(() => {
        done = true;
      });
  });
  expect(done).toBe(false);
  await act(async () => chat.wire.connect());
  await chat.asked(3);
  await chat.reply(timelinePage([], 7));
  await chat.asked(4);
  expect(chat.params()[3]).toEqual({ id: "a", before: 8, limit: 1 });
  await chat.reply(timelinePage([answerRow(7, { part: 2 })], 7, true));
  expect(done).toBe(true);
  expect(chat.feed().row(7)?.part).toBe(2);
});

test("a read the reader asked for goes before the changes", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(101, 200), 7, true));
  await act(async () => chat.notice(8));
  await chat.asked(2);
  await act(async () => chat.notice(9));
  await act(async () => chat.feed().loadOlder());
  await chat.reply(timelinePage([], 8));
  await chat.asked(3);
  expect(chat.params()[2]).toEqual({ id: "a", before: 101, limit: 100 });
});

test("a first page without the front forgets what was listed before it", async () => {
  const chat = await mountFeed();
  await chat.stated(1);
  await chat.state(listing(1, "i1"));
  await chat.reply(timelinePage(answerRows(201, 300), 7, true));
  await act(async () => chat.notice(7, [], 2));
  await chat.state(listing(2));
  await act(async () => chat.notice(8));
  await chat.asked(2);
  await chat.reply(timelinePage([], 8));
  // Its row may be in front of the held ones: that it did not run cannot be said.
  expect(chat.feed().gone("i1")).toBe("unsure");
});

test("to the end while the rows of a returning task are read anew", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(1, 300), 7));
  await act(async () => chat.feed().place(100));
  await act(async () => chat.view.rerender({ id: "b" }));
  await act(async () => chat.view.rerender({ id: "a" }));
  await chat.asked(3);
  await chat.reply(timelinePage(answerRows(301, 400), 9, true));
  await chat.asked(4);
  let done = false;
  await act(async () => {
    void chat
      .feed()
      .toEnd()
      .then(() => {
        done = true;
      });
  });
  expect(done).toBe(false);
  await chat.reply(timelinePage(answerRows(51, 150), 9, true));
  await chat.asked(5);
  expect(chat.params()[4]).toEqual({ id: "a" });
  await chat.reply(timelinePage(answerRows(901, 1000), 9, true));
  expect(done).toBe(true);
  expect(chat.feed().edges().newer).toBe(false);
});

test("to the end after a far row on its way, and several presses read once", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(9901, 10000), 7, true));
  let done = 0;
  await act(async () => {
    void chat.feed().show(4000);
    for (let press = 0; press < 3; press++)
      void chat
        .feed()
        .toEnd()
        .then(() => done++);
  });
  expect(done).toBe(0);
  await chat.asked(2);
  await chat.reply(timelinePage(answerRows(3951, 4050), 7, true));
  await chat.asked(3);
  await chat.reply(timelinePage(answerRows(9901, 10000), 7, true));
  expect(done).toBe(3);
  expect(chat.params()).toHaveLength(3);
  expect(chat.feed().positions().at(-1)).toBe(10000);
});

test("a reread that was out while the task was left ends all the same", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(1, 9), 7));
  let done = 0;
  await act(
    async () =>
      void chat
        .feed()
        .reread(7)
        .then(() => done++),
  );
  await chat.asked(2);
  const late = chat.wire.request("agents.timeline", 1);
  await act(async () => chat.view.rerender({ id: "b" }));
  await act(async () => chat.view.rerender({ id: "a" }));
  await chat.asked(4);
  await act(async () =>
    chat.wire.deliver({ type: "response", id: late.id, result: timelinePage([answerRow(7)], 7, true) }),
  );
  await chat.reply(timelinePage([], 7));
  await chat.asked(5);
  expect(chat.params()[4]).toEqual({ id: "a", before: 8, limit: 1 });
  await chat.reply(timelinePage([answerRow(7, { part: 1 })], 7, true));
  expect(done).toBe(1);
  expect(chat.feed().row(7)?.part).toBe(1);
});

test("a reread asked while one is out reads once more", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(1, 9), 7));
  let done = 0;
  await act(
    async () =>
      void chat
        .feed()
        .reread(7)
        .then(() => done++),
  );
  await act(
    async () =>
      void chat
        .feed()
        .reread(7)
        .then(() => done++),
  );
  await chat.asked(2);
  await chat.reply(timelinePage([answerRow(7, { part: 1 })], 7, true));
  await chat.asked(3);
  expect(done).toBe(1);
  await chat.reply(timelinePage([answerRow(7, { part: 2 })], 7, true));
  expect(done).toBe(2);
});

test("a held row is shown at once while only the feed's own reads are out", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(1, 9), 7));
  await act(async () => chat.notice(8));
  await chat.asked(2);
  expect(await chat.feed().show(3)).toBe(true);
  // Nobody holds it: the rows are there all the same.
  const feed = chat.feed();
  await act(async () => chat.view.rerender({ id: "b" }));
  expect(await feed.show(3)).toBe(true);
  expect(await feed.show(30)).toBe(false);
});

test("an accepted answer is not undone by the first answer after the subscription", async () => {
  const chat = await mountFeed();
  await chat.stated(1);
  await act(async () => chat.feed().accept(conversation({ head: 9 })));
  await chat.state(conversation({ head: 8 }));
  expect(chat.feed().conversation()?.head).toBe(9);
});

test("a row read anew with the same content stays the same object", async () => {
  const chat = await mountFeed();
  await chat.reply(timelinePage(answerRows(1, 9), 7));
  const held = chat.feed().row(9);
  const told = listen(chat.feed(), 9);
  await act(async () => chat.wire.close());
  await act(async () => chat.wire.connect());
  await chat.asked(2);
  // A lower number: the last page is read in place of an equal one.
  await chat.reply(timelinePage([], 3));
  await chat.asked(3);
  await chat.reply(timelinePage(answerRows(1, 9), 3));
  expect(chat.feed().row(9)).toBe(held);
  expect(told).not.toHaveBeenCalled();
});
