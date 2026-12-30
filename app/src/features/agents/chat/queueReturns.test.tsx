import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcError } from "../../../rpc/client";
import type { ChatQueue, ChatTimeline, QueuedInstruction, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { saveStatus, useDraftCopies } from "../detail/draftCopies";
import { DRAFT_KEY } from "../detail/draftStorage";
import { useDrafts, useSending } from "../detail/drafts";
import { chatTask, conversation, profiles } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import { contentKey } from "./content";
import { partsOf, persistedImages, unsavedParts, useParts } from "./parts/parts";
import { takeBack } from "./queueReturns";
import { forgetWindow, outgoing, returned, returns, textHash } from "./submission";
import { composeText, sizedList } from "./testing";

beforeEach(() => {
  sizedList({ width: 800, height: 600, row: 100 });
  localStorage.clear();
  forgetWindow();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  useSending.setState({ keys: {} });
  useParts.setState({ parts: {} });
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
const NOT_SENT = "보내지 않은 지시를 따로 보관했습니다.";
const LOST = "이 지시가 목록에 없습니다. 이미 보냈을 수 있으니 대화에서 확인하세요.";

/** The tab, with an instruction that waits for the user, taken back with the answer lost. */
async function lost(state: QueuedInstruction["state"] = "unknown", initial = "초안") {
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
  if (initial) useDrafts.getState().set("c", initial);
  const view = await open([row("u", { state })]);
  fireEvent.click(await screen.findByRole("button", { name: "초안으로 되돌리기" }));
  await waitFor(() => expect(wire.requests("agents.queue")).toHaveLength(1));
  await act(async () => wire.close());
  await act(async () => wire.connect());
  return {
    get wire() {
      return wire;
    },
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

async function anotherWindow(initial?: string) {
  const chat = await lost("unknown", initial);
  chat.view.unmount();
  chat.anew();
  forgetWindow();
  return chat;
}

const peerWrite = (key: string, newValue: string) =>
  act(async () => {
    const oldValue = localStorage.getItem(key);
    localStorage.setItem(key, newValue);
    window.dispatchEvent(new StorageEvent("storage", { key, oldValue, newValue, storageArea: localStorage }));
  });

test.each(["clear", "replace", "late clear"])("a reopened tab follows another window's recovery %s", async (change) => {
  const chat = await anotherWindow();
  await chat.open([]);
  await screen.findByText(LOST);
  expect(screen.getByText("u의 글")).toBeInTheDocument();
  const sent = chat.wire.sent.length;
  const key = "devbox.chatSubmits";
  const oldValue = localStorage.getItem(key);
  const empty = JSON.stringify({ sent: [], back: [] });
  const next = { task: "c", instruction: "u", text: "u의 말", owner: crypto.randomUUID() };
  const latest = change === "clear" ? empty : JSON.stringify({ sent: [], back: [next] });
  // A clear event can arrive when a newer withdrawal is already in storage.
  if (change === "late clear") localStorage.setItem(key, empty);
  localStorage.setItem(key, latest);
  const newValue = change === "late clear" ? empty : latest;
  await act(async () => {
    window.dispatchEvent(new StorageEvent("storage", { key, oldValue, newValue, storageArea: localStorage }));
  });
  expect(localStorage.getItem(key)).toBe(latest);
  expect(useDrafts.getState().text.c).toBe("초안");
  expect(chat.wire.sent).toHaveLength(sent);
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  if (change === "clear") expect(screen.queryByText(LOST)).not.toBeInTheDocument();
  else {
    expect(screen.getByText(next.text)).toBeInTheDocument();
    expect(screen.getByText(LOST)).toBeInTheDocument();
  }
  expect(screen.queryByText("u의 글")).not.toBeInTheDocument();
});

test("a reopened tab dismisses the new owner of identical words on the first press", async () => {
  const chat = await anotherWindow();
  await chat.open([]);
  await screen.findByText(LOST);
  const sent = chat.wire.sent.length;
  const key = "devbox.chatSubmits";
  const next = { task: "c", instruction: "u", text: "u의 글", owner: crypto.randomUUID() };
  const newValue = JSON.stringify({ sent: [], back: [next] });
  await peerWrite(key, newValue);
  expect(localStorage.getItem(key)).toBe(newValue);
  expect(screen.getByText(next.text)).toBeInTheDocument();
  await act(async () => void fireEvent.click(screen.getByRole("button", { name: "닫기" })));
  expect(JSON.parse(localStorage.getItem(key)!).back).toEqual([]);
  expect(screen.queryByText(LOST)).not.toBeInTheDocument();
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  expect(useDrafts.getState().text.c).toBe("초안");
  expect(chat.wire.sent).toHaveLength(sent);
});

test.each(["초안", "다른 글"])("a reopened tab follows a draft-only change covering %s", async (text) => {
  const chat = await anotherWindow();
  const key = "devbox.chatSubmits";
  const sent = { task: "c", requestId: "u", how: "queue", hash: textHash(text), copy: { text }, unresolved: 1 };
  const book = JSON.stringify({ sent: [sent], back: [] });
  localStorage.setItem(key, book);
  await chat.open([]);
  await screen.findByRole("group", { name: "대화 설정" });
  expect(useDrafts.getState().text.c).toBe("초안");
  if (text === "초안") expect(screen.queryByText(LOST)).not.toBeInTheDocument();
  else await screen.findByText(LOST);
  const count = chat.wire.sent.length;
  const saved = JSON.parse(localStorage.getItem(DRAFT_KEY)!);
  saved.state.text.c = "다른 글";
  saved.state.stamps.c = crypto.randomUUID();
  const newValue = JSON.stringify(saved);
  await peerWrite(DRAFT_KEY, newValue);
  expect(useDrafts.getState().text.c).toBe("다른 글");
  expect(localStorage.getItem(DRAFT_KEY)).toBe(newValue);
  expect(localStorage.getItem(key)).toBe(book);
  expect(chat.wire.sent).toHaveLength(count);
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  if (text === "초안") {
    expect(returns("c")).toEqual([{ instruction: "u", text }]);
    expect(screen.getByRole("list", { name: "전송 예약" })).toHaveTextContent(text);
    expect(screen.getByText(LOST)).toBeInTheDocument();
  } else {
    expect(returns("c")).toEqual([]);
    expect(screen.queryByRole("list", { name: "전송 예약" })).not.toBeInTheDocument();
    expect(screen.queryByText(LOST)).not.toBeInTheDocument();
  }
});

test.each(["stop", "refused", "local"])("a reopened tab follows changes to a recovery image (%s)", async (kind) => {
  const chat = await anotherWindow();
  const copy = { text: "초안", images: ["i"] };
  const hash = textHash(copy.text);
  const stop = { task: "c", key: "u", hash, copy: { ...copy, notSent: true } };
  const refused = { task: "c", requestId: "u", how: "queue", hash, copy, unresolved: 0, outcome: "refused" };
  const saved = kind === "refused" ? { sent: [refused], back: [] } : { sent: [], back: [], stops: [stop] };
  const book = JSON.stringify(saved);
  localStorage.setItem("devbox.chatSubmits", book);
  const key = "devbox.agentParts";
  const image = { id: "i", name: "i.png", mime: "image/png", size: 8 };
  const parts = { c: { images: [image], pending: [], quotes: [] } };
  useParts.setState({ parts });
  localStorage.setItem(key, JSON.stringify(parts));
  await chat.open([]);
  await screen.findByRole("group", { name: "대화 설정" });
  expect(returns("c")).toEqual([]);
  const count = chat.wire.sent.length;
  expect(screen.queryByText(NOT_SENT)).not.toBeInTheDocument();
  await peerWrite(key, "{}");
  expect(returns("c")).toEqual([{ ...copy, instruction: "u", notSent: true }]);
  expect(screen.getByText(NOT_SENT)).toBeInTheDocument();
  expect(screen.getByRole("list", { name: "전송 예약" }).querySelector('[data-image="i"]')).toBeInTheDocument();
  if (kind === "local") {
    await act(async () => {
      useParts.getState().change("c", () => parts.c);
      await navigator.locks.request(DRAFT_KEY, () => {});
    });
  } else await peerWrite(key, JSON.stringify(parts));
  expect(JSON.parse(localStorage.getItem(key)!)).toEqual(parts);
  expect(returns("c")).toEqual([]);
  expect(screen.queryByText(NOT_SENT)).not.toBeInTheDocument();
  expect(useDrafts.getState().text.c).toBe(copy.text);
  expect(localStorage.getItem("devbox.chatSubmits")).toBe(book);
  expect(chat.wire.sent.slice(count).filter((msg) => msg.method !== "agents.attachment")).toEqual([]);
});

test.each(["immediate", "queued", "quota"])("a local edit hides a stop copy after a saved write (%s)", async (when) => {
  const chat = await anotherWindow();
  const copy = { text: "다른 글", notSent: true };
  const stop = { task: "c", key: "u", hash: textHash(copy.text), copy };
  const book = JSON.stringify({ sent: [], back: [], stops: [stop] });
  localStorage.setItem("devbox.chatSubmits", book);
  await chat.open([]);
  await screen.findByText(NOT_SENT);
  const count = chat.wire.sent.length;
  if (when === "quota") {
    const set = Storage.prototype.setItem;
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
      if (key === DRAFT_KEY) throw new DOMException("quota", "QuotaExceededError");
      set.call(this, key, value);
    });
  }
  let release!: () => void;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  const held = when === "queued" && navigator.locks.request(DRAFT_KEY, () => gate);
  try {
    await act(async () => useDrafts.getState().set("c", copy.text));
    if (held) {
      expect(JSON.parse(localStorage.getItem(DRAFT_KEY)!).state.text.c).toBe("초안");
      expect(screen.getByText(NOT_SENT)).toBeInTheDocument();
    }
  } finally {
    await act(async () => {
      release();
      await held;
      await navigator.locks.request(DRAFT_KEY, () => {});
    });
  }
  expect(useDrafts.getState().text.c).toBe(copy.text);
  const saved = JSON.parse(localStorage.getItem(DRAFT_KEY)!).state.text.c;
  if (when === "quota") {
    expect(useDraftCopies.getState().failed.c).toBe(true);
    expect(saved).toBe("초안");
    expect(returns("c")).toEqual([{ ...copy, instruction: "u" }]);
    expect(screen.getByText(NOT_SENT)).toBeInTheDocument();
  } else {
    expect(saved).toBe(copy.text);
    expect(returns("c")).toEqual([]);
    expect(screen.queryByText(NOT_SENT)).not.toBeInTheDocument();
  }
  expect(localStorage.getItem("devbox.chatSubmits")).toBe(book);
  expect(chat.wire.sent).toHaveLength(count);
});

function addQuote() {
  // A note on a quote can be sent before the first text draft exists.
  useParts.getState().change("c", (now) => ({
    ...now,
    quotes: [{ id: "q", text: "인용", source: { kind: "file", path: "a" }, note: "의견", atMs: 1, masked: 0 }],
  }));
  expect(localStorage.getItem(DRAFT_KEY)).toBeNull();
}

test.each(["add", "remove"])("peer-empty drafts follow a marker-only change (%s)", async (change) => {
  const chat = await anotherWindow("");
  addQuote();
  const hash = textHash(contentKey(outgoing("c").content));
  const stops = [{ task: "c", key: "u", hash, copy: { text: "", notSent: true } }];
  const book = JSON.stringify({ sent: [], back: [], stops });
  localStorage.setItem("devbox.chatSubmits", book);
  const state = { text: {}, marks: {} };
  const marker = { inputs: { c: "" }, inputOwners: { c: crypto.randomUUID() } };
  const draft = (marked: boolean) => JSON.stringify({ state: marked ? { ...state, ...marker } : state, version: 0 });
  const adding = change === "add";
  localStorage.setItem(DRAFT_KEY, draft(!adding));
  await chat.open([]);
  await screen.findByRole("group", { name: "대화 설정" });
  const count = chat.wire.sent.length;
  expect(screen.queryByText(NOT_SENT) !== null).toBe(!adding);
  await peerWrite(DRAFT_KEY, draft(adding));
  expect(returns("c")).toEqual(adding ? [{ text: "", notSent: true, instruction: "u" }] : []);
  expect(screen.queryByText(NOT_SENT) !== null).toBe(adding);
  expect(localStorage.getItem(DRAFT_KEY)).toBe(draft(adding));
  expect(localStorage.getItem("devbox.chatSubmits")).toBe(book);
  expect(partsOf("c").quotes[0]?.note).toBe("의견");
  expect(chat.wire.sent).toHaveLength(count);
});

test.each(["local", "peer", "cancelled", "empty"])("a draft covers a stop copy after %s composition", async (where) => {
  const empty = where === "empty";
  const cancelled = where === "cancelled" || empty;
  const chat = await anotherWindow(empty ? "" : "초안");
  if (empty) addQuote();
  const copy = { text: empty ? "" : where === "local" ? "초안한" : "초안", notSent: true };
  const hash = textHash(empty ? contentKey(outgoing("c").content) : copy.text);
  const stop = { task: "c", key: "u", hash, copy };
  const key = "devbox.chatSubmits";
  let book = JSON.stringify({ sent: [], back: [], stops: [stop] });
  localStorage.setItem(key, book);
  const draft = () => JSON.parse(localStorage.getItem(DRAFT_KEY)!);
  if (where === "peer") {
    const saved = draft();
    saved.state.inputs = { c: "before" };
    localStorage.setItem(DRAFT_KEY, JSON.stringify(saved));
  }
  await chat.open([]);
  if (!cancelled) await screen.findByText(NOT_SENT);
  const count = chat.wire.sent.length;
  if (cancelled) {
    const box = await screen.findByRole("textbox", { name: "에이전트에게 보낼 지시" });
    expect(screen.queryByText(NOT_SENT)).not.toBeInTheDocument();
    const saved = localStorage.getItem(DRAFT_KEY);
    fireEvent.compositionStart(box);
    const back = [{ task: "other", instruction: "v", text: "다른 글" }];
    book = JSON.stringify({ sent: [], back, stops: [stop] });
    await peerWrite(key, book);
    expect(screen.getByText(NOT_SENT)).toBeInTheDocument();
    await act(async () => {
      await navigator.locks.request(DRAFT_KEY, async () => {
        fireEvent.compositionEnd(box);
        await new Promise((ok) => setTimeout(ok, 0));
      });
      await navigator.locks.request(DRAFT_KEY, () => {});
    });
    expect(localStorage.getItem(DRAFT_KEY)).toBe(saved);
  } else if (where === "local") {
    const box = screen.getByRole("textbox", { name: "에이전트에게 보낼 지시" });
    fireEvent.compositionStart(box);
    composeText("한");
    expect(draft().state.inputs.c).toBeDefined();
    expect(screen.getByText(NOT_SENT)).toBeInTheDocument();
    fireEvent.compositionEnd(box);
    await waitFor(() => expect(draft().state.inputs?.c).toBeUndefined());
  } else {
    const saved = draft();
    delete saved.state.inputs;
    await peerWrite(DRAFT_KEY, JSON.stringify(saved));
  }
  if (empty) {
    expect(localStorage.getItem(DRAFT_KEY)).toBeNull();
    expect(partsOf("c").quotes[0]?.note).toBe("의견");
  } else expect(draft().state.text.c).toBe(copy.text);
  expect(returns("c")).toEqual([]);
  expect(screen.queryByText(NOT_SENT)).not.toBeInTheDocument();
  expect(localStorage.getItem(key)).toBe(book);
  expect(chat.wire.sent).toHaveLength(count);
});

test.each(["image", "draft"])("a peer uncovers a copy while a local %s edit cannot be saved", async (kind) => {
  const chat = await anotherWindow();
  const copy = { text: "초안", images: ["i"], notSent: true };
  const stop = { task: "c", key: "u", hash: textHash(copy.text), copy };
  const book = JSON.stringify({ sent: [], back: [], stops: [stop] });
  localStorage.setItem("devbox.chatSubmits", book);
  const image = { id: "i", name: "i.png", mime: "image/png", size: 8 };
  const parts = { c: { images: [image], pending: [], quotes: [] } };
  useParts.setState({ parts });
  localStorage.setItem("devbox.agentParts", JSON.stringify(parts));
  await chat.open([]);
  await screen.findByRole("group", { name: "대화 설정" });
  const key = kind === "image" ? "devbox.agentParts" : DRAFT_KEY;
  const oldValue = localStorage.getItem(key)!;
  const set = Storage.prototype.setItem;
  const quota = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, name, value) {
    if (name === key) throw new DOMException("quota", "QuotaExceededError");
    set.call(this, name, value);
  });
  try {
    await act(async () => {
      if (kind === "image") {
        const images = [image, { ...image, id: "mine", name: "mine.png" }];
        useParts.getState().change("c", (now) => ({ ...now, images }));
      } else useDrafts.getState().set("c", "초안 유지");
      await navigator.locks.request(DRAFT_KEY, () => {});
    });
    if (kind === "image") expect(unsavedParts("c")).toBe(true);
    else expect(useDraftCopies.getState().failed.c).toBe(true);
    expect(localStorage.getItem(key)).toBe(oldValue);
    expect(returns("c")).toEqual([]);
    expect(screen.queryByText(NOT_SENT)).not.toBeInTheDocument();
    const count = chat.wire.sent.length;
    const state = { text: { c: "다른 글" }, marks: {}, stamps: { c: crypto.randomUUID() } };
    const newValue = kind === "image" ? "{}" : JSON.stringify({ state, version: 0 });
    // Only this window failed to save. The peer writes without the quota fault.
    set.call(localStorage, key, newValue);
    await act(async () => {
      window.dispatchEvent(new StorageEvent("storage", { key, oldValue, newValue, storageArea: localStorage }));
    });
    if (kind === "image") {
      expect(unsavedParts("c")).toBe(true);
      expect(partsOf("c").images.map((item) => item.id)).toEqual(["i", "mine"]);
      expect(persistedImages("c", ["i"])).toBe(false);
    } else expect(useDrafts.getState().text.c).toBe("초안 유지");
    expect(localStorage.getItem(key)).toBe(newValue);
    expect(localStorage.getItem("devbox.chatSubmits")).toBe(book);
    expect(returns("c")).toEqual([{ ...copy, instruction: "u" }]);
    expect(screen.getByText(NOT_SENT)).toBeInTheDocument();
    expect(chat.wire.sent.slice(count).filter((msg) => msg.method !== "agents.attachment")).toEqual([]);
  } finally {
    quota.mockRestore();
    if (kind === "draft") act(() => saveStatus("c", false));
    // Release the fixture's unsaved selection without marking the shared task deleted.
    if (unsavedParts("c")) act(() => useParts.getState().change("c", () => ({ images: [], pending: [], quotes: [] })));
  }
});

test.each(["초안으로 옮기기", "닫기"])("a stale submission's [%s] leaves a later withdrawal alone", async (name) => {
  const chat = await anotherWindow();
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
  act(() => returns("c").forEach(({ instruction }) => returned("c", instruction)));
  chat.view.unmount();
  await chat.open([row("u", { state: "unknown" })]);
  fireEvent.click(await screen.findByRole("button", { name: "초안으로 되돌리기" }));
  await waitFor(() => expect(chat.wire.requests("agents.queue")).toHaveLength(2));
  const { id } = chat.wire.request("agents.queue", -1);
  await act(async () => chat.wire.deliver({ type: "response", id, error: { code: "agents.chat_off" } }));
  expect(returns("c")).toEqual([]);
});
