import { act, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import type { ChatConversation, ChatTimeline } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { useDrafts } from "../detail/drafts";
import type { AgentTask } from "../model";
import { chatTask, conversation, profiles } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import { feedOf } from "./feed";

/** One instruction, which is what the tab waits for. */
export const history: ChatTimeline = {
  items: [
    { position: 1, atMs: 1, turn: null, open: false, body: { kind: "user", text: "처음" }, part: 0, shown: null },
  ],
  change: 1,
  more: false,
};

/** The tool has given no sign for too long: only the clock of the screen went on. */
export function silence() {
  vi.spyOn(Date, "now").mockReturnValue(Date.now() + 31_000);
  // As the next second does.
  act(() => useDrafts.setState({}));
}

/** The tab of an open conversation in the state `state`. */
export async function mountTab(
  state: Partial<ChatConversation> = {},
  task: AgentTask = chatTask("c"),
  rows = history,
  popout = false,
  /** What is drawn of the rows. */
  seen: string | RegExp = "처음",
) {
  const wire = new ProjectWire();
  const view = render(
    <RpcProvider client={wire.client}>
      <ChatTab task={task} popout={popout} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(1));
  await act(async () => wire.reply("agents.timeline", rows));
  await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(1));
  await act(async () => wire.reply("agents.profiles", { items: profiles }));
  await act(async () => wire.reply("agents.conversation", conversation("c", state)));
  await screen.findByText(seen);
  let head = 1;
  return Object.assign(wire, {
    become: (next: Partial<ChatConversation>) =>
      act(async () => feedOf(wire.client, "c").accept(conversation("c", { head: ++head, ...next }))),
    show: (node: ReactNode) => view.rerender(<RpcProvider client={wire.client}>{node}</RpcProvider>),
  });
}
/** What is announced. Some of its boxes are there before they say anything. */
export const said = () => screen.queryAllByRole("status").filter((each) => each.textContent);
export const line = () => said()[0]?.textContent ?? "";
