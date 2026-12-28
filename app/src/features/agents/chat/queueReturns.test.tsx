import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcError } from "../../../rpc/client";
import type { ChatQueue, ChatTimeline, QueuedInstruction, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { useDrafts, useSending } from "../detail/drafts";
import { chatTask, conversation, profiles } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import { takeBack } from "./queueReturns";
import { forgetWindow, returned, returns, textHash } from "./submission";
import { sizedList } from "./testing";

beforeEach(() => {
  sizedList({ width: 800, height: 600, row: 100 });
  localStorage.clear();
  forgetWindow();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  useSending.setState({ keys: {} });
});
afterEach(cleanup);

const row = (id: string, over: Partial<QueuedInstruction> = {}): QueuedInstruction => ({
  id,
  content: { type: "text", text: `${id}의 글` },
  state: "queued",
  reason: null,
  version: 3,
  atMs: 1,
  ...over,
});
const queue = (items: QueuedInstruction[]): ChatQueue => ({ paused: null, direct: null, items });

test("an unknown handler outcome preserves the queue copy, a refusal before admission does not", async () => {
  const withdraw = (id: string, code: "result_unknown" | "request_capacity") =>
    takeBack("c", row(id), async () => {
      throw new RpcError(code);
    });
  await expect(withdraw("saved", "result_unknown")).rejects.toMatchObject({ code: "result_unknown" });
  forgetWindow();
  expect(returns("c")).toContainEqual(expect.objectContaining({ instruction: "saved", text: "saved의 글" }));
  await expect(withdraw("not-run", "request_capacity")).rejects.toMatchObject({ code: "request_capacity" });
  expect(returns("c").map((r) => r.instruction)).toEqual(["saved"]);
});

const user = (position: number, instruction: string): TimelineItem => ({
  position,
  atMs: position,
  turn: null,
  open: false,
  body: { kind: "user", text: "보낸 지시", instruction },
  part: 0,
  shown: null,
});
const page = (items: TimelineItem[], change: number): ChatTimeline => ({ items, change, more: false });
const LOST = "이 지시가 목록에 없습니다. 이미 보냈을 수 있으니 대화에서 확인하세요.";

/** The tab, with an instruction that waits for the user, taken back with the answer lost. */
async function lost(state: QueuedInstruction["state"] = "unknown") {
  let wire = new ProjectWire();
  const tab = () => (
    <RpcProvider client={wire.client}>
      <ChatTab task={chatTask("c")} />
    </RpcProvider>
  );
  const reads = () => wire.requests("agents.timeline");
  const open = async (items: QueuedInstruction[]) => {
    const states = wire.requests("agents.conversation").length;
    const pages = reads().length;
    const view = render(tab());
    await waitFor(() => expect(reads()).toHaveLength(pages + 1));
    await act(async () => wire.reply("agents.timeline", page([user(1, "earlier")], 1)));
    await waitFor(() => expect(wire.requests("agents.conversation").length).toBeGreaterThan(states));
    await act(async () => {
      wire.reply("agents.profiles", { items: profiles });
      wire.reply("agents.conversation", conversation("c", { queue: queue(items) }));
    });
    return view;
  };
  useDrafts.getState().set("c", "초안");
  const view = await open([row("u", { state })]);
  fireEvent.click(await screen.findByRole("button", { name: "초안으로 되돌리기" }));
  await waitFor(() => expect(wire.requests("agents.queue")).toHaveLength(1));
  await act(async () => wire.close());
  await act(async () => wire.connect());
  return {
    wire,
    view,
    open,
    /** Another window: it shares the storage and holds nothing of the conversation. */
    anew() {
      wire = new ProjectWire();
    },
    /** The list read again, without the row, then the read of changes that was started for it. */
    async dropped() {
      await waitFor(() => expect(reads()).toHaveLength(2));
      await act(async () => wire.reply("agents.timeline", page([], 1)));
      const states = wire.requests("agents.conversation");
      await waitFor(() => expect(states.length).toBeGreaterThan(1));
      await act(async () => wire.reply("agents.conversation", conversation("c", { queue: queue([]) })));
      await waitFor(() => expect(reads()).toHaveLength(3));
    },
    read: (items: TimelineItem[]) => act(async () => wire.reply("agents.timeline", page(items, 2))),
  };
}

test("a_returned_text_survives_a_lost_answer", async () => {
  const chat = await lost();
  await chat.dropped();
  expect(useDrafts.getState().text.c).toBe("초안");
  expect(screen.queryByText(LOST)).not.toBeInTheDocument();
  await chat.read([]);
  await waitFor(() => expect(useDrafts.getState().text.c).toBe("초안\n\nu의 글"));
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

test("a returned text that turns out to have been delivered stays out of the draft", async () => {
  const chat = await lost();
  await chat.dropped();
  await chat.read([user(2, "u")]);
  expect(useDrafts.getState().text.c).toBe("초안");
  expect(screen.queryByText("u의 글")).not.toBeInTheDocument();
});

test.each(["초안으로 옮기기", "닫기"])("a window drawn anew only offers the returned text: %s", async (name) => {
  const chat = await lost();
  chat.view.unmount();
  chat.anew();
  await chat.open([]);
  await screen.findByText(LOST);
  expect(screen.getByText("u의 글")).toBeInTheDocument();
  expect(useDrafts.getState().text.c).toBe("초안");
  await act(async () => void fireEvent.click(screen.getByRole("button", { name })));
  expect(screen.queryByText(LOST)).not.toBeInTheDocument();
  expect(useDrafts.getState().text.c).toBe(name === "닫기" ? "초안" : "초안\n\nu의 글");
});

test.each(["초안으로 옮기기", "닫기"])("a stale submission's [%s] leaves a later withdrawal alone", async (name) => {
  const chat = await lost();
  chat.view.unmount();
  chat.anew();
  forgetWindow();
  const key = "devbox.chatSubmits";
  const text = "원래 보낸 글";
  const sent = { task: "c", requestId: "u", how: "queue", hash: textHash(text), copy: { text }, unresolved: 1 };
  localStorage.setItem(key, JSON.stringify({ sent: [sent], back: [] }));
  await chat.open([]);
  await screen.findByText(LOST);
  expect(screen.getByText(text)).toBeInTheDocument();
  const action = screen.getByRole("button", { name });
  // The other window saw this reservation, edited it and started taking it back.
  // This window's storage event is still in transit.
  const next = { task: "c", instruction: "u", text: "다른 창에서 고친 예약", owner: "later" };
  localStorage.setItem(key, JSON.stringify({ sent: [], back: [next] }));
  await act(async () => void fireEvent.click(action));
  expect(useDrafts.getState().text.c).toBe("초안");
  expect(JSON.parse(localStorage.getItem(key)!).back).toEqual([next]);
  expect(screen.getByText(next.text)).toBeInTheDocument();
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
});

test("a late verdict for an earlier withdrawal never restores another owner's copy", async () => {
  const chat = await lost();
  await chat.dropped();
  const key = "devbox.chatSubmits";
  const next = { task: "c", instruction: "u", text: "u의 글", owner: "later" };
  localStorage.setItem(key, JSON.stringify({ sent: [], back: [next] }));
  await chat.read([]);
  expect(useDrafts.getState().text.c).toBe("초안");
  expect(JSON.parse(localStorage.getItem(key)!).back).toEqual([next]);
  await screen.findByText(LOST);
});

test("a window that did not ask only offers a returned text", async () => {
  const chat = await lost();
  // The same storage, seen by a window that pressed nothing.
  forgetWindow();
  await chat.dropped();
  await chat.read([]);
  await screen.findByText(LOST);
  expect(useDrafts.getState().text.c).toBe("초안");
  await act(async () => void fireEvent.click(screen.getByRole("button", { name: "초안으로 옮기기" })));
  expect(useDrafts.getState().text.c).toBe("초안\n\nu의 글");
});

test.each(["agents.instruction_changed", "agents.chat_off"])(
  "a second press refused with %s does not lose the text of the first",
  async (code) => {
    const chat = await lost();
    // Another tab and back, and pressed before the list is read again.
    chat.view.unmount();
    await chat.open([row("u", { state: "unknown" })]);
    fireEvent.click(await screen.findByRole("button", { name: "초안으로 되돌리기" }));
    await waitFor(() => expect(chat.wire.requests("agents.queue")).toHaveLength(2));
    await act(async () =>
      chat.wire.deliver({
        type: "response",
        id: chat.wire.request("agents.queue", -1).id,
        error: { code },
      }),
    );
    const sub = chat.wire.sent.filter((m) => m.topic === "agents.timeline_changed").at(-1)!;
    const states = chat.wire.requests("agents.conversation").length;
    const pages = chat.wire.requests("agents.timeline").length;
    const payload = { id: "c", change: 1, head: 2, live: [] };
    await act(async () => chat.wire.deliver({ type: "event", subId: sub.id, rev: "20", payload }));
    await waitFor(() => expect(chat.wire.requests("agents.conversation").length).toBeGreaterThan(states));
    await act(async () => chat.wire.reply("agents.conversation", conversation("c", { queue: queue([]) })));
    await waitFor(() => expect(chat.wire.requests("agents.timeline").length).toBeGreaterThan(pages));
    await chat.read([]);
    await waitFor(() => expect(useDrafts.getState().text.c).toBe("초안\n\nu의 글"));
  },
);

/** Another button of the row, before the list is read again: the connection is back, and the old row still there. */
const pressAfter = async (name: string, state: QueuedInstruction["state"]) => {
  const chat = await lost(state);
  const button = screen.getByRole("button", { name });
  await waitFor(() => expect(button).not.toHaveAttribute("aria-disabled"));
  fireEvent.click(button);
  await waitFor(() => expect(chat.wire.requests("agents.queue")).toHaveLength(2));
  return chat;
};
const others = [
  ["전송 예약", "refused"],
  ["지우기", "refused"],
  ["전달됨으로 표시", "unknown"],
] as const;

test.each(others)("[%s] on a row that was taken back after all leaves its text", async (name, state) => {
  const chat = await pressAfter(name, state);
  const { id } = chat.wire.request("agents.queue", -1);
  await act(async () => chat.wire.deliver({ type: "response", id, error: { code: "agents.instruction_changed" } }));
  await chat.dropped();
  await chat.read([]);
  await waitFor(() => expect(useDrafts.getState().text.c).toBe("초안\n\nu의 글"));
});

test.each(others)("[%s] that the daemon took settles an earlier taking back", async (name, state) => {
  const chat = await pressAfter(name, state);
  expect(returns("c")).toHaveLength(1);
  await act(async () => chat.wire.reply("agents.queue", queue([])));
  expect(returns("c")).toEqual([]);
  await chat.dropped();
  await chat.read([]);
  expect(useDrafts.getState().text.c).toBe("초안");
});

test("a first press that is refused leaves no text behind", async () => {
  const chat = await lost();
  // Nothing left over from the lost try: what follows is a first one.
  returns("c").forEach(({ instruction }) => returned("c", instruction));
  chat.view.unmount();
  await chat.open([row("u", { state: "unknown" })]);
  fireEvent.click(await screen.findByRole("button", { name: "초안으로 되돌리기" }));
  await waitFor(() => expect(chat.wire.requests("agents.queue")).toHaveLength(2));
  const { id } = chat.wire.request("agents.queue", -1);
  await act(async () => chat.wire.deliver({ type: "response", id, error: { code: "agents.chat_off" } }));
  expect(returns("c")).toEqual([]);
});
