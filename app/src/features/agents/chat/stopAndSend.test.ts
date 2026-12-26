import { act, cleanup, fireEvent, renderHook, screen, waitFor, within } from "@testing-library/react";
import type { ChatConversation, SubmitInstruction } from "../../../rpc/gen/rpc";
import { ProjectWire } from "../../projects/test-wire";
import { child, group } from "../delegation/test-children";
import { draftOf, useDrafts, useSending } from "../detail/drafts";
import { conversation } from "../test-fixtures";
import { feedOf } from "./feed";
import { partsOf, useParts } from "./parts/parts";
import { forgetMessage, lastRun, stopAndSend } from "./stopAndSend";
import { forgetWindow, intoDraft, returned, returns, submission } from "./submission";
import { row, turn } from "./test-composer";
import { mountTab } from "./test-tab";
import { rpcWrapper, sizedList, typeText } from "./testing";
import { useFeed } from "./useFeed";

const UNCONFIRMED = "중단을 확인하지 못해 보내지 않았습니다. 지금 상태를 보고 다시 보내세요.";
const ADDED = "앞의 글은 지금 쓰던 글 끝에 넣었습니다.";
const MAYBE = "앞의 지시를 보냈는지 확인하지 못했습니다. 이미 보냈을 수 있으니 대화에서 확인하세요.";

beforeEach(() => {
  localStorage.clear();
  useParts.setState({ parts: {} });
  useDrafts.setState({ text: { c: "대신 할 일" }, marks: {}, revisions: {}, added: {} });
  useSending.setState({ keys: {} });
  forgetWindow();
  forgetMessage("c");
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

/** A conversation that answers `t1`, on screen. */
async function answering(over: Partial<ChatConversation> = {}) {
  const wire = new ProjectWire();
  const view = renderHook(({ id }) => useFeed(id), { initialProps: { id: "c" }, wrapper: rpcWrapper(wire) });
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(1));
  await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(1));
  await act(async () => {
    wire.reply("agents.timeline", { items: [], change: 1, more: false });
    wire.reply("agents.conversation", conversation("c", { turn, ...over }));
  });
  const feed = feedOf(wire.client, "c");
  let head = 1;
  const become = (state: Partial<ChatConversation>) =>
    act(async () => feed.accept(conversation("c", { head: ++head, ...state })));
  const refuse = (method: string, code: string) =>
    act(async () => wire.deliver({ type: "response", id: wire.request(method, -1).id, error: { code } }));
  const ended = vi.fn();
  const done = stopAndSend(wire.client, feed, "t1").then(ended);
  const stopped = () => act(async () => wire.reply("agents.interrupt", {}));
  const submits = () => wire.requests("agents.submit").map(({ params }) => params as SubmitInstruction);
  /** The requests that change something, in their order. */
  const sent = () =>
    wire.sent.flatMap(({ method }) =>
      ["agents.interrupt", "agents.submit", "agents.queue"].includes(method as string) ? [method] : [],
    );
  const accepted = () =>
    act(async () => {
      wire.reply("agents.submit", row(submits().at(-1)!.requestId));
      await done;
    });
  return { wire, view, feed, become, refuse, done, ended, stopped, submits, sent, accepted };
}

test.each(["storage", "conflict"])("a delayed interrupt keeps both drafts on %s", async (why) => {
  useParts.getState().change("c", (now) => ({
    ...now,
    quotes: [{ id: "q", text: "인용", source: { kind: "file", path: "file" }, note: "", atMs: 1, masked: 0 }],
  }));
  const chat = await answering();
  act(() => useDrafts.getState().set("c", "새로 쓴 글"));
  await chat.stopped();
  const original = Storage.prototype.setItem;
  const writes = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
    if (why === "storage" && key === "devbox.chatSubmits") throw new Error("quota");
    original.call(this, key, value);
  });
  let release = () => {};
  let other: Promise<unknown> | undefined;
  try {
    if (why === "conflict") {
      vi.resetModules();
      const otherWindow = await import("./submission");
      other = otherWindow.post({ id: "c", missed: () => {} }, otherWindow.outgoing("c"), "queue", async () => {
        await new Promise<void>((resolve) => {
          release = resolve;
        });
        return undefined;
      });
    }
    await chat.become({});
    await chat.done;
    expect(chat.submits()).toEqual([]);
    expect(lastRun("c").sent).not.toBe(true);
    expect(draftOf("c").text).toBe("새로 쓴 글\n\n대신 할 일");
    expect(partsOf("c").quotes[0]?.id).toBe("q");
    expect(lastRun("c").message).toContain(ADDED);
  } finally {
    writes.mockRestore();
    release();
    await other;
  }
});

test("the answer is stopped, and once it is over the instruction goes, each once", async () => {
  const chat = await answering();
  expect(lastRun("c").running).toBe(true);
  expect(chat.wire.request("agents.interrupt").params).toEqual({
    id: "c",
    generation: 1,
    what: { type: "turn", turn: "t1" },
  });
  await chat.stopped();
  await chat.become({ turn, stopping: Date.now(), interrupting: true });
  expect(chat.submits()).toEqual([]);
  await chat.become({ queue: { paused: "interrupted", direct: null, items: [] } });
  expect(chat.sent()).toEqual(["agents.interrupt", "agents.submit"]);
  expect(chat.submits()[0]).toEqual({
    id: "c",
    requestId: expect.any(String),
    generation: 1,
    content: { type: "text", text: "대신 할 일" },
    how: { type: "send" },
  });
  expect(lastRun("c").running).toBe(true);
  await chat.accepted();
  expect(lastRun("c")).toMatchObject({ running: false, sent: true });
  expect(lastRun("c").message).toBeUndefined();
  expect(draftOf("c").text).toBe("");
  expect(useSending.getState().keys.c).toBe(false);
  expect(chat.sent()).toHaveLength(2);
});

test("an instruction that was added before is waited for as well", async () => {
  const chat = await answering({ sending: 1 });
  await chat.stopped();
  await chat.become({ sending: 1 });
  expect(chat.submits()).toEqual([]);
  await chat.become({});
  expect(chat.submits()).toHaveLength(1);
  await chat.accepted();
});

test("what is written meanwhile stays, and the text of the press goes", async () => {
  const chat = await answering();
  act(() => useDrafts.getState().set("c", "다시 고친 글"));
  await chat.stopped();
  await chat.become({});
  expect(chat.submits()[0]!.content).toEqual({ type: "text", text: "대신 할 일" });
  await chat.accepted();
  expect(draftOf("c").text).toBe("다시 고친 글");
});

test("it goes on when no screen shows the conversation any more", async () => {
  const chat = await answering();
  const follows = chat.wire.sent.find(({ topic }) => topic === "agents.timeline_changed")!;
  chat.view.rerender({ id: "d" });
  await chat.stopped();
  // It still hears of the conversation, and reads it.
  const payload = { id: "c", change: 1, head: 2, live: [] };
  await act(async () => chat.wire.deliver({ type: "event", subId: follows.id, rev: "2", payload }));
  const reads = () =>
    chat.wire.requests("agents.conversation").filter(({ params }) => (params as { id: string }).id === "c");
  await waitFor(() => expect(reads()).toHaveLength(2));
  const result = conversation("c", { head: 2 });
  await act(async () => chat.wire.deliver({ type: "response", id: reads()[1]!.id, result }));
  expect(chat.submits()).toHaveLength(1);
  await chat.accepted();
  expect(draftOf("c").text).toBe("");
  // Then nobody holds the conversation: nothing is read of it again.
  await act(async () => chat.feed.retry());
  expect(reads()).toHaveLength(2);
});

test("stopping_a_finished_answer_sends_nothing", async () => {
  const chat = await answering();
  await chat.become({});
  await chat.refuse("agents.interrupt", "agents.turn_over");
  await chat.done;
  expect(chat.submits()).toEqual([]);
  expect(draftOf("c").text).toBe("대신 할 일");
  expect(lastRun("c")).toMatchObject({ running: false, message: UNCONFIRMED });
  expect(useSending.getState().keys.c).toBe(false);
});

test("a stop whose answer was lost sends nothing, also when the turn ends", async () => {
  const chat = await answering();
  await act(async () => chat.wire.close());
  await chat.done;
  await act(async () => chat.wire.connect());
  await chat.become({});
  expect(chat.submits()).toEqual([]);
  expect(lastRun("c").message).toBe(UNCONFIRMED);
  expect(draftOf("c").text).toBe("대신 할 일");
});

test("a_tool_that_does_not_stop_gets_nothing", async () => {
  const chat = await answering();
  vi.useFakeTimers();
  await chat.stopped();
  await chat.become({ turn, stopping: Date.now(), interrupting: true });
  await act(async () => void vi.advanceTimersByTime(9_000));
  expect(chat.ended).not.toHaveBeenCalled();
  await act(async () => void vi.advanceTimersByTime(1_500));
  await chat.done;
  // Nor when it stops after all.
  await chat.become({});
  expect(chat.submits()).toEqual([]);
  expect(lastRun("c").message).toBe(UNCONFIRMED);
  expect(draftOf("c").text).toBe("대신 할 일");
});

test.each<[string, Partial<ChatConversation>]>([
  ["was opened again", { generation: 2 }],
  ["has failed", { process: "off", failure: { type: "lost" } }],
])("a conversation that %s meanwhile gets nothing", async (_name, state) => {
  const chat = await answering();
  await chat.stopped();
  await chat.become(state);
  await chat.done;
  expect(chat.submits()).toEqual([]);
  expect(lastRun("c").message).toBe(UNCONFIRMED);
});

test("a refused instruction is not sent again, and the daemon says why", async () => {
  const chat = await answering();
  await chat.stopped();
  await chat.become({ turn: { ...turn, id: "own", by: "tool" } });
  await chat.refuse("agents.submit", "agents.turn_running");
  await chat.done;
  expect(chat.submits()).toHaveLength(1);
  expect(lastRun("c").message).toContain("답변 중이라 보내지 않았습니다");
  expect(draftOf("c").text).toBe("대신 할 일");
});

test("an instruction whose answer was lost keeps its number for the next press", async () => {
  const chat = await answering();
  await chat.stopped();
  await chat.become({});
  await act(async () => chat.wire.close());
  await chat.done;
  const { requestId } = chat.submits()[0]!;
  expect(draftOf("c").text).toBe("대신 할 일");
  expect(lastRun("c")).toMatchObject({ running: false, requestId });
  expect(submission("c", "대신 할 일", "queue")).toEqual({ requestId, how: "send" });
});

type Chat = Awaited<ReturnType<typeof answering>>;
const ways: [string, (chat: Chat) => Promise<void>, string][] = [
  ["the stop is refused", (chat) => chat.refuse("agents.interrupt", "agents.turn_over"), UNCONFIRMED],
  [
    "the stop is not confirmed",
    async (chat) => {
      await chat.stopped();
      await chat.become({ process: "off", failure: { type: "lost" } });
    },
    UNCONFIRMED,
  ],
  [
    "the instruction is refused",
    async (chat) => {
      await chat.stopped();
      await chat.become({});
      await chat.refuse("agents.submit", "agents.turn_running");
    },
    "답변 중이라 보내지 않았습니다",
  ],
];
describe.each(ways)("when %s", (_name, fail, message) => {
  test.each([
    ["is unchanged", "대신 할 일", "대신 할 일"],
    ["goes on", "대신 할 일 그리고 그 다음", "대신 할 일 그리고 그 다음"],
    ["has it at its end", "먼저\n대신 할 일", "먼저\n대신 할 일"],
    ["only begins alike", "대신 할 일과 그 다음", "대신 할 일과 그 다음\n\n대신 할 일"],
    ["only ends alike", "그대신 할 일", "그대신 할 일\n\n대신 할 일"],
    ["is another one", "다시 고친 글", "다시 고친 글\n\n대신 할 일"],
    ["was emptied", "", "대신 할 일"],
  ])("the text of the press is in the draft, once, that %s", async (_draft, draft, kept) => {
    const chat = await answering();
    act(() => useDrafts.getState().set("c", draft));
    await act(async () => {
      await fail(chat);
      await chat.done;
    });
    expect(draftOf("c").text).toBe(kept);
    expect(returns("c")).toEqual([]);
    expect(lastRun("c").message).toContain(message);
    // Said where it was put behind other words.
    expect(lastRun("c").message!.endsWith(ADDED)).toBe(kept !== draft && draft !== "");
  });
});

test("a reservation of the same words that was there before is another instruction", async () => {
  const queue = {
    paused: null,
    direct: null,
    items: [row("i0", { state: "queued", content: { type: "text", text: "대신 할 일" } })],
  };
  const chat = await answering({ queue });
  act(() => useDrafts.getState().set("c", "다시 고친 글"));
  await chat.become({ turn, queue });
  await chat.refuse("agents.interrupt", "agents.turn_over");
  await chat.done;
  expect(draftOf("c").text).toBe("다시 고친 글\n\n대신 할 일");
  expect(lastRun("c").message).toBe(`${UNCONFIRMED} ${ADDED}`);
});

test.each<[string, string[], string]>([
  ["the sent text goes", ["되돌린 글"], "되돌린 글"],
  ["also with more than one", ["되돌린 글", "  또 하나"], "되돌린 글\n\n  또 하나"],
  ["the same words are another instruction", ["대신 할 일"], "대신 할 일"],
])("the app puts texts behind the draft during the wait: %s", async (_name, texts, left) => {
  const chat = await answering();
  act(() => {
    for (const text of texts) intoDraft("c", text);
  });
  await chat.stopped();
  await chat.become({});
  await chat.accepted();
  expect(draftOf("c").text).toBe(left);
});

test.each<[string, string, string]>([
  ["the sent part", "대신 할 일들", "대신 할 일들\n\n되돌린 글"],
  ["what stands behind it", "대신 할 일 그리고 더", "대신 할 일 그리고 더\n\n되돌린 글"],
])("what the user changed leaves the draft as it is: %s", async (_name, draft, left) => {
  for (const first of ["the user", "the app"]) {
    useDrafts.setState({ text: { c: "대신 할 일" }, marks: {}, revisions: {}, added: {} });
    const chat = await answering();
    act(() => {
      if (first === "the user") useDrafts.getState().set("c", draft);
      intoDraft("c", "되돌린 글");
      if (first === "the app") useDrafts.getState().set("c", left);
    });
    await chat.stopped();
    await chat.become({});
    await chat.accepted();
    expect(draftOf("c").text).toBe(left);
    cleanup();
  }
});

test("a text that another window reserved meanwhile does not come back into the draft", async () => {
  const chat = await answering();
  // That window emptied the draft, which they share.
  act(() => useDrafts.getState().set("c", ""));
  const items = [row("i1", { state: "queued", content: { type: "text", text: "대신 할 일" } })];
  await chat.become({ turn, queue: { paused: null, direct: null, items } });
  await chat.refuse("agents.interrupt", "agents.turn_over");
  await chat.done;
  expect(draftOf("c").text).toBe("");
  expect(returns("c")).toEqual([]);
  expect(lastRun("c").message).toBe(UNCONFIRMED);
});

/** The instruction went out, and the connection broke before the answer. */
const lose = async (chat: Chat) => {
  await chat.stopped();
  await chat.become({});
  await act(async () => chat.wire.close());
  await chat.done;
};
test.each(["대신 할 일", "대신 할 일 그리고 그 다음"])("after a lost answer the draft '%s' stays", async (draft) => {
  const chat = await answering();
  act(() => useDrafts.getState().set("c", draft));
  await lose(chat);
  expect(draftOf("c").text).toBe(draft);
  expect(returns("c")).toEqual([]);
  expect(lastRun("c").message).toContain("확인하지 못했습니다");
});

test.each(["다시 고친 글", ""])("a text that may have arrived is not added to the draft '%s'", async (draft) => {
  const chat = await answering();
  act(() => useDrafts.getState().set("c", draft));
  await lose(chat);
  expect(draftOf("c").text).toBe(draft);
  const { requestId } = chat.submits()[0]!;
  // The queue's list has it, with the question whether it arrived.
  expect(returns("c")).toEqual([{ instruction: requestId, text: "대신 할 일" }]);
  expect(lastRun("c")).toMatchObject({ message: MAYBE, requestId });
  returned("c", requestId);
});

test("nor one that went out before with no answer, when the stop is not confirmed", async () => {
  const { requestId } = submission("c", "대신 할 일", "queue");
  const chat = await answering();
  act(() => useDrafts.getState().set("c", "다시 고친 글"));
  await chat.refuse("agents.interrupt", "agents.turn_over");
  await chat.done;
  expect(draftOf("c").text).toBe("다시 고친 글");
  expect(returns("c")).toEqual([{ instruction: requestId, text: "대신 할 일" }]);
  expect(lastRun("c").message).toBe(UNCONFIRMED);
});

test("while one runs another press does nothing", async () => {
  const chat = await answering();
  await stopAndSend(chat.wire.client, chat.feed, "t1");
  expect(chat.sent()).toEqual(["agents.interrupt"]);
  await chat.refuse("agents.interrupt", "agents.turn_over");
  await chat.done;
});

test("it_names_what_stops_too", async () => {
  sizedList({ width: 800, height: 600, row: 100 });
  const wire = await mountTab({ turn, delegates: true });
  await waitFor(() => expect(wire.requests("agents.children")).toHaveLength(1));
  await act(async () => wire.reply("agents.children", group(child(), child("waiting", 2), child("inTerminal", 3))));
  await screen.findByRole("button", { name: /^맡긴 작업 3/ });
  expect(screen.getByTitle("맡긴 작업 2개도 함께 멈춥니다")).toHaveTextContent("중단");
  act(() => typeText("바꿀 지시"));
  fireEvent.click(screen.getByRole("button", { name: "중단하고 보내기" }));
  const dialog = screen.getByRole("dialog");
  expect(dialog).toHaveTextContent("맡긴 작업 2개도 함께 멈춥니다: 검토, 시험");
  expect(dialog).not.toHaveTextContent("문서");
  fireEvent.click(within(dialog).getByRole("button", { name: "취소" }));
  expect(wire.requests("agents.interrupt")).toHaveLength(0);
  act(() => {
    for (const sub of wire.sent.filter((m) => m.topic === "agents.changed"))
      wire.deliver({ type: "event", subId: sub.id, rev: "2", payload: { id: "c", rev: "2" } });
  });
  await waitFor(() => expect(wire.requests("agents.children")).toHaveLength(2));
  await act(async () => wire.reply("agents.children", group()));
  await waitFor(() => expect(screen.queryByRole("button", { name: /^맡긴 작업 3/ })).toBeNull());
  fireEvent.click(screen.getByRole("button", { name: "중단하고 보내기" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  await waitFor(() => expect(wire.requests("agents.interrupt")).toHaveLength(1));
  await act(async () => wire.fail("agents.interrupt"));
});
