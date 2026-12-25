import { EditorView } from "@codemirror/view";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import type { ComponentProps } from "react";
import type { ChatConversation, QueuedInstruction, SubmitInstruction, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { chatTask, conversation } from "../test-fixtures";
import { Composer } from "./Composer";
import { feedOf } from "./feed";
import { pressKey, typeText } from "./testing";

export type Props = Partial<ComponentProps<typeof Composer>> & {
  state?: Partial<ChatConversation>;
  items?: TimelineItem[];
};
export const turn = { id: "t1", by: "user" as const, startedMs: 1 };
export const row = (id: string, over: Partial<QueuedInstruction> = {}): QueuedInstruction => ({
  id,
  content: { type: "text", text: "보낼 글" },
  state: "sending",
  reason: null,
  version: 1,
  atMs: 1,
  ...over,
});

/** The box of the conversation `c` (or of another task) in a window of its own. */
export async function mount(first: Props = {}, wire = new ProjectWire()) {
  const feed = (props: Props) => feedOf(wire.client, props.task?.id ?? "c");
  const put = (props: Props) => act(() => feed(props).accept(conversation(props.task?.id ?? "c", props.state)));
  const node = ({ state, items, ...props }: Props) => (
    <RpcProvider client={wire.client}>
      <Composer task={chatTask(props.task?.id ?? "c")} feed={feed(props)} {...props} />
    </RpcProvider>
  );
  put(first);
  const view = render(node(first));
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  const box = () => within(view.container).getByLabelText("에이전트에게 보낼 지시");
  /** Writes over what is there. */
  const type = (value: string) => {
    pressKey({ key: "a", ctrlKey: true });
    typeText(value);
  };
  const press = () => pressKey({ key: "Enter", ctrlKey: true });
  const sent = (count: number) => waitFor(() => expect(wire.requests("agents.submit")).toHaveLength(count));
  const params = (index = -1) => wire.request("agents.submit", index).params as SubmitInstruction;
  /** As the daemon does it: a repeat of a request under its `clientRequestId` gets the first answer once more. */
  const answer = (over: Partial<QueuedInstruction> = {}) =>
    act(async () => {
      const { clientRequestId } = wire.request("agents.submit", -1);
      const before = wire.requests("agents.submit").slice(0, -1);
      const again = clientRequestId !== undefined && before.some((each) => each.clientRequestId === clientRequestId);
      wire.reply("agents.submit", row(params().requestId, again ? {} : over));
    });
  const refuse = (code: string, method = "agents.submit") =>
    act(async () => wire.deliver({ type: "response", id: wire.request(method, -1).id, error: { code } }));
  /** The connection breaks before the answer, and comes back. */
  const lose = async () => {
    await act(async () => wire.close());
    await act(async () => wire.connect());
    await waitFor(() => expect(wire.client.state).toBe("ready"));
  };
  return {
    wire,
    view,
    box,
    text: () => EditorView.findFromDOM(box())!.state.doc.toString(),
    type,
    press,
    sent,
    params,
    answer,
    refuse,
    lose,
    /** The state is another one, whatever is on screen. */
    become: (state: Partial<ChatConversation>) => put({ state }),
    show: (props: Props) => {
      put(props);
      view.rerender(node(props));
    },
    /** The rows of the conversation are read. */
    async read(items: TimelineItem[]) {
      act(() => void feed({}).retain());
      await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(1));
      await act(async () => wire.reply("agents.timeline", { items, change: 1, more: false }));
    },
  };
}
/** Answer one pending source check with the same text. */
export async function answerMask(wire: ProjectWire, count = 1) {
  await waitFor(() => expect(wire.requests("secrets.mask")).toHaveLength(count));
  const { text } = wire.request("secrets.mask", -1).params as { text: string };
  await act(async () => wire.reply("secrets.mask", { text, count: 0 }));
}
export const button = (name: RegExp) => screen.getByRole("button", { name });
export const names = (...list: string[]) => ({ commands: list.map((name) => ({ name, description: "" })) });
export const commandLine = () => screen.queryByText(/^명령으로 보냅니다/)?.textContent;
