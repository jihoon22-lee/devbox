import { act, cleanup, waitFor } from "@testing-library/react";
import { emptyLayout, newLeaf } from "../../../workbench/layout";
import { useWorkbench } from "../../../workbench/store";
import { useAgentsUi } from "../ui";
import { watchChatActivation } from "./chatActivation";
import { mountFeed, openRow, timelinePage } from "./testing";

const show = (id: string) => {
  const root = newLeaf({ kind: "agent", id });
  useWorkbench.setState({ layout: { active: id, tabs: [{ id, root, focused: "agent:" + id }], recent: [id] } });
};

let stop: (() => void) | undefined;
afterEach(() => {
  stop?.();
  useWorkbench.setState({ layout: emptyLayout() });
  useAgentsUi.setState({ detailTabs: {} });
  cleanup();
  vi.restoreAllMocks();
});

async function away() {
  const chat = await mountFeed();
  await chat.reply(timelinePage([{ ...openRow(1, "first", 4), continuation: "one" }], 2));
  chat.view.rerender({ id: "b" });
  await chat.asked(2);
  show("b");
  stop = watchChatActivation(chat.wire.client);
  return chat;
}

test("a returning conversation registers and reads before the pane mounts and hands off once", async () => {
  const chat = await away();
  show("a");
  expect(chat.params()).toHaveLength(3);
  expect(chat.params()[2]).toMatchObject({ id: "a", afterChange: 2, resume: [{ part: 4 }] });
  chat.view.rerender({ id: "a" });
  // The fake transport queues its subscription ACK on the next microtask.
  await act(async () => {});
  await act(async () => {
    chat.wire.reply("agents.timeline", timelinePage([{ ...openRow(1, "!", 5), continuation: "one", afterPart: 4 }], 3));
  });
  await waitFor(() => expect(chat.texts()).toEqual(["first!"]));
  expect(chat.reads()).toHaveLength(3);
});

test("skips unseen, hidden and non-conversation panes and releases a superseded tab", async () => {
  const chat = await away();
  show("never-opened");
  const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
  show("a");
  visibility.mockReturnValue("visible");
  show("b");
  useAgentsUi.setState({ detailTabs: { a: "changes" } });
  show("a");
  expect(chat.reads()).toHaveLength(2);
  show("b");
  useAgentsUi.setState({ detailTabs: {} });
  show("a");
  expect(chat.reads()).toHaveLength(3);
  show("b");
  await act(async () => {});
  chat.view.rerender({ id: "a" });
  await chat.asked(4);
  expect(chat.texts()).toEqual(["first"]);
});

test("an activation without a pane releases its temporary subscription on the next task", async () => {
  const chat = await away();
  const stops = () => chat.wire.sent.filter((frame) => frame.type === "unsubscribe").length;
  const before = stops();
  show("a");
  expect(chat.reads()).toHaveLength(3);
  await waitFor(() => expect(stops()).toBe(before + 1));
  chat.view.rerender({ id: "a" });
  await chat.asked(4);
});
