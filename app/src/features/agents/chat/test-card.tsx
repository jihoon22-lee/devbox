import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ChatAsk, ChatFile, ChatItemBody, RequestState, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { useDrafts } from "../detail/drafts";
import { chatTask, conversation } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import { openedOf } from "./opened";
import { fakeClock } from "./test-layout";
import { row, sizedList } from "./testing";

/** Before each test: nothing is left of the one before. A card counts from the frame that shows it. */
export function freshCards() {
  const { later, tick } = fakeClock();
  sizedList({ width: 800, height: 600, row: 100 });
  useDrafts.setState({ text: {}, revisions: {} });
  openedOf("c").clear();
  localStorage.clear();
  return { later, tick };
}

export type CardBody = Extract<ChatItemBody, { kind: "request" }>;
type Permission = Extract<ChatAsk, { type: "permission" }>;
export const permission = (over: Partial<Permission> = {}): ChatAsk => ({
  type: "permission",
  action: "command",
  subject: "touch a.txt",
  files: [],
  ...over,
});
export const file = (diff: string, over: Partial<ChatFile> = {}): ChatFile => ({
  path: "a.txt",
  change: { type: "edit" },
  diff,
  leftOut: 0,
  ...over,
});
export const changes = (...files: ChatFile[]) => permission({ action: "files", subject: "", files });
export const plus = (count: number, mark = "줄") =>
  Array.from({ length: count }, (_, at) => `+${mark}${at + 1}`).join("\n");
export function card(position: number, over: Partial<CardBody> = {}, shown = `shown-${position}`): TimelineItem {
  const state: RequestState = over.state ?? { type: "open" };
  const body: CardBody = {
    kind: "request",
    id: `r${position}`,
    ask: permission(),
    answers: ["allowOnce", "refuse"],
    complete: true,
    ...over,
    state,
  };
  const open = state.type === "open" || state.type === "answering";
  return row(position, body, { open, shown: state.type === "open" ? shown : null });
}
export const refused: RequestState = { type: "answered", answer: { type: "choice", choice: "refuse" } };

/** The tab of a conversation with these rows. */
export async function mountCards(
  items: TimelineItem[],
  over: Parameters<typeof conversation>[1] = {},
  task = chatTask("c"),
) {
  const wire = new ProjectWire();
  const view = render(
    <RpcProvider client={wire.client}>
      <ChatTab task={task} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(1));
  await act(async () => wire.reply("agents.timeline", { items, change: 1, more: false }));
  await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(1));
  await act(async () => wire.reply("agents.conversation", conversation("c", over)));
  // React Query tells its readers in a later task.
  await act(() => new Promise((done) => setTimeout(done, 10)));
  let change = 1;
  /** A change notice and the answer to the read it asks for. */
  const push = async (...rows: TimelineItem[]) => {
    const reads = wire.requests("agents.timeline").length;
    const sub = wire.sent.filter((m) => m.topic === "agents.timeline_changed").at(-1)!;
    const payload = { id: "c", change: ++change, head: 0, live: [] };
    await act(async () => wire.deliver({ type: "event", subId: sub.id, rev: "2", payload }));
    await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(reads + 1));
    await act(async () => wire.reply("agents.timeline", { items: rows, change, more: false }));
  };
  /** Answers the read of one row. */
  const reread = async (item: TimelineItem) => {
    await waitFor(() => expect(wire.requests("agents.timeline").at(-1)).toMatchObject({ params: { limit: 1 } }));
    await act(async () => wire.reply("agents.timeline", { items: [item], change, more: false }));
  };
  const sent = () => wire.requests("agents.respond");
  const refuse = (code: string) =>
    act(async () => wire.deliver({ type: "response", id: sent().at(-1)!.id, error: { code } }));
  return { wire, view, push, reread, refuse, sent };
}
export const log = () => screen.getByRole("log");
export const button = (name: string) => screen.getByRole("button", { name });
export const press = (element: HTMLElement) => act(async () => fireEvent.click(element));
export const expectOff = (element: HTMLElement) => expect(element).toHaveAttribute("aria-disabled", "true");
export const expectOn = (element: HTMLElement) => expect(element).not.toHaveAttribute("aria-disabled");
export const box = (position: number) => log().querySelector(`[data-row="${position}"]`);
