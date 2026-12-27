import { act, cleanup, waitFor } from "@testing-library/react";
import { changeVisibility, mountFeed, openRow, timelinePage } from "./testing";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const prefix = { ...openRow(1, "before", 2), continuation: "series" };
const appended = { ...openRow(1, "!", 3), continuation: "series", afterPart: 2 };

async function returning() {
  let visibility: DocumentVisibilityState = "visible";
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => visibility);
  const chat = await mountFeed();
  await chat.reply(timelinePage([prefix], 7));
  visibility = "hidden";
  await changeVisibility();
  const { wire } = chat;
  const deliver = wire.deliver.bind(wire);
  const replies: { type: string; id: number }[] = [];
  vi.spyOn(wire, "deliver").mockImplementation((msg) => {
    const ack = msg as (typeof replies)[number];
    if (ack.type === "subscribed") replies.push(ack);
    else deliver(msg);
  });
  visibility = "visible";
  await changeVisibility();
  expect(replies).toHaveLength(1);
  expect(chat.texts()).toEqual(["before"]);
  const sent = wire.sent.slice(wire.sent.findLastIndex((message) => message.type === "subscribe"));
  expect(sent[0]?.topic).toBe("agents.timeline_changed");
  expect(
    sent
      .slice(1)
      .map((message) => message.method)
      .sort(),
  ).toEqual(["agents.conversation", "agents.timeline"]);
  expect(chat.params()[1]).toMatchObject({ afterChange: 7, resume: [{ part: 2, bytes: 6 }] });
  return { ...chat, replies, deliver };
}

test("a resumed tab sends both reads behind registration without waiting a round trip", async () => {
  const chat = await returning();
  await act(async () => chat.deliver(chat.replies[0]));
  await chat.reply(timelinePage([appended], 7));
  expect(chat.texts()).toEqual(["before!"]);
  expect(chat.reads()).toHaveLength(2);
  expect(chat.states()).toHaveLength(2);
});

test("an answer received before confirmation is discarded and read again", async () => {
  const chat = await returning();
  await chat.reply(timelinePage([appended], 7));
  expect(chat.texts()).toEqual(["before"]);
  await act(async () => chat.deliver(chat.replies[0]));
  await chat.asked(3);
  await chat.reply(timelinePage([openRow(1, "fresh", 0)], 8));
  expect(chat.texts()).toEqual(["fresh"]);
});

test.each([true, false])("replies batched with an ACK respect wire order, ACK first %s", async (first) => {
  const chat = await returning();
  await act(async () => {
    if (first) chat.deliver(chat.replies[0]);
    chat.deliver({ type: "response", id: chat.reads()[1]!.id, result: timelinePage([appended], 7) });
    if (!first) chat.deliver(chat.replies[0]);
  });
  if (first) {
    expect(chat.reads()).toHaveLength(2);
    expect(chat.texts()).toEqual(["before!"]);
  } else {
    expect(chat.reads()).toHaveLength(3);
    expect(chat.texts()).toEqual(["before"]);
  }
});

test("an explicit reread with unchanged rows still supersedes an earlier offer", async () => {
  const chat = await returning();
  const old = chat.reads()[1]!;
  await act(async () => chat.feed().retry());
  await chat.asked(3);
  await chat.reply(timelinePage([prefix], 7));
  await act(async () => chat.deliver(chat.replies[0]));
  await act(async () => chat.deliver({ type: "response", id: old.id, error: { code: "internal" } }));
  expect(chat.reads()).toHaveLength(4);
  expect(chat.feed().status().error).toBeNull();
  await chat.reply(timelinePage([appended], 7));
  expect(chat.texts()).toEqual(["before!"]);
});

test("a retried registration does not adopt an earlier response even if it arrives late", async () => {
  const chat = await returning();
  const old = chat.reads()[1]!;
  await act(async () => chat.deliver({ type: "response", id: chat.replies[0]!.id, error: { code: "internal" } }));
  await waitFor(() => expect(chat.replies).toHaveLength(2));
  await act(async () => chat.deliver(chat.replies[1]));
  await chat.asked(3);
  await act(async () => chat.deliver({ type: "response", id: old.id, result: timelinePage([appended], 7) }));
  expect(chat.texts()).toEqual(["before"]);
  await chat.reply(timelinePage([openRow(1, "recovered", 0)], 9));
  expect(chat.texts()).toEqual(["recovered"]);
  expect(chat.states()).toHaveLength(3);
});
