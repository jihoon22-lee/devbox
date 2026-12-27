import { EditorView } from "@codemirror/view";
import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { createElement, type ReactNode } from "react";
import type { ChatConversation, ChatItemBody, ChatTimeline, RequestState, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import type { PressedKey } from "../detail/composeKey";
import { chatTask, conversation as resting } from "../test-fixtures";
import { ChatList, type ListHandle, useList } from "./ChatList";
import { drawPieces } from "./drawPieces";
import type { Feed } from "./feed";
import { ListProvider } from "./listHandle";
import { OpenedContext, openedOf } from "./opened";
import { useFeed } from "./useFeed";

/** A conversation at rest, its tool running. */
export function conversation(over: Partial<ChatConversation> = {}): ChatConversation {
  return resting(over.id ?? "a", over);
}

export function row(position: number, body: ChatItemBody, over: Partial<TimelineItem> = {}): TimelineItem {
  return { position, atMs: position, turn: null, open: false, body, part: 0, shown: null, ...over };
}

/** Answers the first two requests of a feed that is held. */
export async function openFeed(
  wire: ProjectWire,
  id: string,
  rows: TimelineItem[],
  over: Partial<ChatConversation> = {},
): Promise<void> {
  await waitFor(() => {
    expect(wire.requests("agents.timeline").length).toBeGreaterThan(0);
    expect(wire.requests("agents.conversation").length).toBeGreaterThan(0);
  });
  await act(async () => {
    wire.reply("agents.timeline", { items: rows, change: 1, more: false });
    wire.reply("agents.conversation", conversation({ id, ...over }));
  });
}

const answer = (text: string): ChatItemBody => ({ kind: "answer", text, questions: [] });
export const answerRow = (position: number, over: Partial<TimelineItem> = {}) =>
  row(position, answer(`r${position}`), over);
export const answerRows = (from: number, to: number) =>
  Array.from({ length: to - from + 1 }, (_, i) => answerRow(from + i));
export const openRow = (position: number, text: string, part: number) =>
  row(position, answer(text), { open: true, part });
export const sentRow = (position: number, instruction: string) =>
  row(position, { kind: "user", text: instruction, instruction });
export const requestRow = (position: number, state: RequestState = { type: "open" }) =>
  row(
    position,
    {
      kind: "request",
      id: `q${position}`,
      ask: { type: "permission", action: "command", subject: "rm -rf build", files: [] },
      answers: ["allowOnce", "refuse"],
      complete: true,
      state,
    },
    {
      open: state.type === "open" || state.type === "answering",
      shown: state.type === "open" ? `shown-${position}` : null,
    },
  );
export const timelinePage = (items: TimelineItem[], change: number, more = false): ChatTimeline => ({
  items,
  change,
  more,
});

export const rpcWrapper = (wire: ProjectWire) =>
  function Wrapper({ children }: { children: ReactNode }) {
    return createElement(RpcProvider, { client: wire.client, children });
  };

/** The requests a feed makes and the answers it gets. */
export function wired(wire: ProjectWire) {
  const reads = () => wire.requests("agents.timeline");
  const states = () => wire.requests("agents.conversation");
  const params = () => reads().map((request) => request.params);
  const asked = (count: number) => waitFor(() => expect(reads()).toHaveLength(count));
  const stated = (count: number) => waitFor(() => expect(states()).toHaveLength(count));
  const reply = (result: ChatTimeline) => act(async () => wire.reply("agents.timeline", result));
  const state = (result: unknown) => act(async () => wire.reply("agents.conversation", result));
  const notice = (
    change: number,
    live: { position: number; part: number; text: string }[] = [],
    head = 0,
    id = "a",
  ) => {
    const sub = wire.sent.filter((m) => m.topic === "agents.timeline_changed").at(-1)!;
    wire.deliver({ type: "event", subId: sub.id, rev: "2", payload: { id, change, head, live } });
  };
  const reconnect = async () => {
    await act(async () => wire.close());
    await act(async () => wire.connect());
  };
  return { wire, reads, states, params, asked, stated, reply, state, notice, reconnect };
}

export const heldRows = (feed: Feed) => feed.positions().map((position) => feed.row(position)!);
export const heldTexts = (feed: Feed) =>
  heldRows(feed).map((item) => (item.body.kind === "answer" ? item.body.text : ""));

/** The feed of `a`, drawn and waiting for its first page. */
export async function mountFeed() {
  const wire = new ProjectWire();
  const view = renderHook(({ id }) => useFeed(id), { initialProps: { id: "a" }, wrapper: rpcWrapper(wire) });
  const chat = wired(wire);
  await chat.asked(1);
  const feed = () => view.result.current;
  return { ...chat, view, feed, texts: () => heldTexts(feed()) };
}

/** The frame in which the pieces that wait are drawn. */
export const nextFrame = () => act(() => new Promise<void>((done) => void drawPieces(done)));

export async function changeVisibility() {
  await act(async () => {
    fireEvent(document, new Event("visibilitychange"));
  });
}

/** Counts what is told to the readers of `what`. */
export function listen(feed: Feed, what: Parameters<Feed["subscribe"]>[0]) {
  const told = vi.fn();
  feed.subscribe(what, told);
  return told;
}

const offsets = new WeakMap<Element, number>();
/** Of the last `sizedList`. */
let sizes = { resized: async () => {} };

/**
 * Gives the list a size: jsdom lays nothing out, and a list without a height draws no row. A row is
 * `row` high, or that for each of its chunks, or what `tall` says, and `view.fold` higher for each
 * fold that is open. Call it before every test.
 */
export function sizedList({ width, height, row }: { width: number; height: number; row: number }) {
  const view = { width, height, row, fold: 0 };
  const tall = new Map<number, number>();
  const watched = new Set<{ by: object; element: Element; size: number; tell(entries: ResizeObserverEntry[]): void }>();
  const isList = (el: Element) => el.getAttribute("role") === "log";
  const heightOf = (el: Element) => {
    if (isList(el)) return view.height;
    if (el.hasAttribute("data-chunk")) return view.row;
    if (el.hasAttribute("data-part")) return el.childElementCount * view.row;
    const drawn = el.hasAttribute("data-index") ? el.querySelector<HTMLElement>("[data-row]") : el;
    if (!(drawn instanceof HTMLElement) || !drawn.dataset.row) return 0;
    const chunks = Math.max(1, drawn.querySelectorAll("[data-chunk]").length);
    const folds = drawn.querySelectorAll("button[aria-expanded='true']").length;
    return (tall.get(Number(drawn.dataset.row)) ?? chunks * view.row) + folds * view.fold;
  };
  vi.spyOn(Element.prototype, "clientWidth", "get").mockImplementation(function (this: Element) {
    return isList(this) ? view.width : 0;
  });
  vi.spyOn(Element.prototype, "clientHeight", "get").mockImplementation(function (this: Element) {
    return isList(this) ? view.height : 0;
  });
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(function (this: HTMLElement) {
    return heightOf(this);
  });
  vi.spyOn(HTMLElement.prototype, "offsetTop", "get").mockImplementation(function (this: HTMLElement) {
    const first = "part" in this.dataset ? (this.firstElementChild as HTMLElement) : this;
    return Number(first?.dataset.chunk ?? 0) * view.row;
  });
  vi.spyOn(Element.prototype, "scrollHeight", "get").mockImplementation(function (this: Element) {
    const rows = this.querySelector<HTMLElement>(":scope > div");
    return Math.max(this.clientHeight, Number.parseFloat(rows?.style.height ?? "") || 0);
  });
  vi.spyOn(Element.prototype, "scrollTop", "get").mockImplementation(function (this: Element) {
    // A list that became shorter is not scrolled past its end.
    return Math.min(offsets.get(this) ?? 0, this.scrollHeight - this.clientHeight);
  });
  vi.spyOn(Element.prototype, "scrollTop", "set").mockImplementation(function (this: Element, top: number) {
    offsets.set(this, Math.max(0, Math.min(top, this.scrollHeight - this.clientHeight)));
  });
  Element.prototype.scrollTo = function (this: Element, to?: ScrollToOptions | number) {
    if (typeof to === "object" && to.top !== undefined) this.scrollTop = to.top;
  };
  window.ResizeObserver = class {
    constructor(private readonly tell: ResizeObserverCallback) {}
    observe(element: Element) {
      // The first height is told as well.
      watched.add({ by: this, element, size: -1, tell: (entries) => this.tell(entries, this) });
    }
    unobserve(element: Element) {
      for (const each of watched) if (each.by === this && each.element === element) watched.delete(each);
    }
    disconnect() {
      for (const each of watched) if (each.by === this) watched.delete(each);
    }
  };
  /** Tells of every height that is another one now, as the browser does before it paints. */
  const resized = () =>
    act(async () => {
      for (const each of [...watched]) {
        const blockSize = heightOf(each.element);
        if (blockSize === each.size) continue;
        each.size = blockSize;
        const size = [{ blockSize, inlineSize: view.width }];
        each.tell([{ target: each.element, borderBoxSize: size } as unknown as ResizeObserverEntry]);
      }
    });
  sizes = { resized };
  return { view, tall, resized };
}

/** The list of the conversation `a` with a field beside it, and its first page. */
export async function mountList(first?: ChatTimeline, { wire = new ProjectWire(), popout = false } = {}) {
  let handle: ListHandle | undefined;
  const task = { ...chatTask("a"), workdir: "/work" };
  function Lists() {
    handle = useList();
    return (
      <>
        <ChatList feed={useFeed("a")} task={task} popout={popout} />
        <input aria-label="작성칸" />
      </>
    );
  }
  const before = wire.requests("agents.timeline").length;
  const tree = (
    <RpcProvider client={wire.client}>
      <OpenedContext.Provider value={openedOf("a")}>
        <ListProvider>
          <Lists />
        </ListProvider>
      </OpenedContext.Provider>
    </RpcProvider>
  );
  const view = render(tree);
  const chat = wired(wire);
  await chat.asked(before + 1);
  if (first) await chat.reply(first);
  let change = first?.change ?? 0;
  /** A change notice and the answer to the read it asks for. */
  const push = async (...items: TimelineItem[]) => {
    const reads = chat.reads().length;
    await act(async () => chat.notice(++change));
    await chat.asked(reads + 1);
    await chat.reply(timelinePage(items, change));
  };
  /** One piece of text, drawn. */
  const piece = async (position: number, part: number, text: string) => {
    await act(async () => chat.notice(change, [{ position, part, text }]));
    await nextFrame();
  };
  const log = () => screen.getByRole("log", { name: "대화" });
  const drawn = () => [...log().querySelectorAll<HTMLElement>("[data-row]")].map((each) => Number(each.dataset.row));
  /** A scroll of the reader's. */
  const scrollTo = async (top: number) => {
    await act(async () => {
      log().scrollTop = top;
      fireEvent.scroll(log());
    });
    // Rows that come on screen during a scroll are measured before the browser paints.
    await sizes.resized();
  };
  /** The first row on screen, and how far its top is above the top of the list. */
  const top = () => {
    const { scrollTop } = log();
    const rows = [...log().querySelectorAll<HTMLElement>("[data-index]")].map((each) => ({
      position: Number(each.querySelector<HTMLElement>("[data-row]")?.dataset.row),
      top: Number(/translateY\((.*)px\)/.exec(each.style.transform)?.[1]),
      height: each.offsetHeight,
    }));
    const row = rows.find((each) => each.top + each.height > scrollTop);
    return row && { position: row.position, inside: scrollTop - row.top };
  };
  const fromEnd = () => log().scrollHeight - log().clientHeight - log().scrollTop;
  const following = () => log().dataset.following === "true";
  return { ...chat, view, push, piece, log, drawn, scrollTo, top, fromEnd, following, list: () => handle! };
}

/** Lets frames pass: a place that is gone to must stand still for some. */
export const frames = (count: number) =>
  act(async () => {
    for (let i = 0; i < count; i++) await new Promise<void>((done) => requestAnimationFrame(() => done()));
  });

/** The conversation's editor that has the focus, or the only one on screen. */
export function chatEditor(): EditorView {
  const focused = document.activeElement?.closest<HTMLElement>(".cm-editor");
  return EditorView.findFromDOM(focused ?? screen.getByRole("textbox", { name: "에이전트에게 보낼 지시" }))!;
}
/** The text in it. Its DOM also holds what is written in an empty one. */
export const boxText = () => chatEditor().state.doc.toString();

const putIn = (text: string, userEvent: string) =>
  act(() => {
    const view = chatEditor();
    view.dispatch(view.state.replaceSelection(text), { userEvent });
  });
/** Writes `text` at the cursor as if typed. */
export function typeText(text: string): void {
  putIn(text, "input.type");
}
export function pasteText(text: string): void {
  putIn(text, "input.paste");
}
/** A step of a composition: `text` in place of the `over` letters before the cursor. */
export function composeText(text: string, over = 0): void {
  act(() => {
    const view = chatEditor();
    const { head } = view.state.selection.main;
    const spec = {
      changes: { from: head - over, to: head, insert: text },
      selection: { anchor: head - over + text.length },
    };
    view.dispatch(spec, { userEvent: "input.type.compose" });
  });
}
/** Presses and releases a key in the editor. */
export function pressKey(init: PressedKey): void {
  const { contentDOM } = chatEditor();
  fireEvent.keyDown(contentDOM, init);
  fireEvent.keyUp(contentDOM, init);
}
