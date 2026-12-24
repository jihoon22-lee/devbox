import { act, fireEvent, renderHook, waitFor } from "@testing-library/react";
import { createElement, type ReactNode } from "react";
import type { ChatConversation, ChatItemBody, ChatTimeline, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { conversation as resting } from "../test-fixtures";
import type { Feed } from "./feed";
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

export const nextFrame = () => act(() => new Promise<void>((done) => requestAnimationFrame(() => done())));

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
