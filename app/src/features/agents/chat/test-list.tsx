import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ChatItemBody, ChatTimeline, RequestState, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { ChatItems, useListedChat } from "./ChatItems";
import { useFeed } from "./useFeed";

// The message list as the tests of it draw it: a layout jsdom does not have, rows and a fake daemon.
export const ROW = 50;
export const VIEW = 200;
export const FOLD = 300;
const offsets = new WeakMap<Element, number>();
// Off unless a test is about folds: walking every row for every row is too slow for 400 of them.
export const folding = { measured: false };
const folds = (el: Element) =>
  folding.measured ? [...el.getElementsByTagName("details")].filter((fold) => fold.open) : [];
const height = (el: Element) => ROW + folds(el).length * FOLD;
/** What the rows before `el` take; all of them without one. The positions of the rows of a test follow on. */
const above = (log: Element, el?: Element) => {
  const [first, second] = [log.children[0] as HTMLElement | undefined, log.children[1] as HTMLElement | undefined];
  // The one child that is no row stands first: [앞 내용 더 보기] or a note.
  const lead = first?.dataset.position === undefined ? 1 : 0;
  const from = Number((lead ? second : first)?.dataset.position);
  const place = (el as HTMLElement | undefined)?.dataset.position;
  const count = !el ? log.childElementCount : place === undefined ? 0 : Number(place) - from + lead;
  const open = folds(log).filter(
    (fold) => !el || (!el.contains(fold) && el.compareDocumentPosition(fold) & Node.DOCUMENT_POSITION_PRECEDING),
  );
  return count * ROW + open.length * FOLD;
};
/** Call once in a test file: the layout stubs before every test, and their removal after it. */
export function listLayout() {
  beforeEach(() => {
    folding.measured = false;
    // jsdom lays nothing out: every child of the log is one row of 50px, and more with an open fold.
    const stubs: PropertyDescriptorMap = {
      offsetTop: {
        configurable: true,
        get(this: Element) {
          return above(this.parentElement!, this);
        },
      },
      offsetHeight: {
        configurable: true,
        get(this: Element) {
          return height(this);
        },
      },
    };
    Object.defineProperties(HTMLElement.prototype, stubs);
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(VIEW);
    vi.spyOn(Element.prototype, "scrollHeight", "get").mockImplementation(function (this: Element) {
      return above(this);
    });
    vi.spyOn(Element.prototype, "scrollTop", "get").mockImplementation(function (this: Element) {
      return offsets.get(this) ?? 0;
    });
    vi.spyOn(Element.prototype, "scrollTop", "set").mockImplementation(function (this: Element, value: number) {
      offsets.set(this, Math.max(0, Math.min(value, this.scrollHeight - this.clientHeight)));
    });
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    Reflect.deleteProperty(HTMLElement.prototype, "offsetTop");
    Reflect.deleteProperty(HTMLElement.prototype, "offsetHeight");
  });
}

export const row = (position: number, body: ChatItemBody, over: Partial<TimelineItem> = {}): TimelineItem => ({
  position,
  atMs: position,
  turn: null,
  open: false,
  body,
  part: 0,
  shown: null,
  ...over,
});
export const answer = (position: number, text = `r${position}`) =>
  row(position, { kind: "answer", text, questions: [] });
export const answers = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => answer(from + i));
export const page = (items: TimelineItem[], change: number, more = false): ChatTimeline => ({ items, change, more });
export const output = (text = "", leftOut = 0) => ({ text, leftOut });
export const request = (position: number, state: RequestState = { type: "open" }) =>
  row(
    position,
    {
      kind: "request",
      id: "q",
      ask: { type: "permission", action: "command", subject: "rm -rf build", files: [] },
      answers: ["allowOnce", "refuse"],
      complete: true,
      state,
    },
    { open: state.type === "open" || state.type === "answering" },
  );

export let held: ReturnType<typeof useListedChat>;
function Harness() {
  held = useListedChat(useFeed("a"));
  return <ChatItems chat={held} workdir="/work" />;
}
export async function mount(first?: ChatTimeline) {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <Harness />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(1));
  const reply = (result: ChatTimeline) => act(async () => wire.reply("agents.timeline", result));
  if (first) await reply(first);
  const notice = (change: number, live: { position: number; part: number; text: string }[] = []) => {
    const sub = wire.sent.filter((m) => m.topic === "agents.timeline_changed").at(-1)!;
    wire.deliver({ type: "event", subId: sub.id, rev: "2", payload: { id: "a", change, head: 0, live } });
  };
  /** A change notice and the answer to the read it asks for. */
  let change = first?.change ?? 0;
  const push = async (...items: TimelineItem[]) => {
    const reads = wire.requests("agents.timeline").length;
    await act(async () => notice(++change));
    await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(reads + 1));
    await reply(page(items, change));
  };
  const log = () => screen.getByRole("log", { name: "대화" });
  const rows = () => [...log().querySelectorAll<HTMLElement>("[data-position]")];
  const scrollTo = (top: number) => {
    log().scrollTop = top;
    fireEvent.scroll(log());
  };
  return { wire, reply, notice, push, log, rows, scrollTo };
}
