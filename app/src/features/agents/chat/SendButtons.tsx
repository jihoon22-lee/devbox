import type { ReactNode } from "react";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Kbd } from "../../../ui";
import { usePreferences } from "../../settings/preferences";
import { useDrafts } from "../detail/drafts";
import type { AgentTask } from "../model";
import type { Feed } from "./feed";
import { useStopAndSend } from "./stopAndSend";
import { PassingButton } from "./toComposer";
import { toolText } from "./toolText";
import { useChatStatus } from "./useChatStatus";
import { useConversation } from "./useFeed";

/**
 * What can be done with the text that is written, as `chatStatus` says. The first button submits the form, which is
 * the same as the key: its name says what a press does.
 */
export function SendButtons({
  task,
  feed,
  busy,
  steering,
  onSteer,
  onInstead,
}: {
  task: AgentTask;
  feed: Feed;
  /** An instruction is on its way. */
  busy: boolean;
  /** Into the answer. */
  steering: boolean;
  /** Both are called with the turn that was on screen. */
  onSteer(turn: string): void;
  onInstead(turn: string): void;
}): ReactNode {
  const { compose, primary } = useChatStatus(feed, task);
  const tool = useConversation(feed, (now) => now.tool) ?? "";
  const written = useDrafts(({ text }) => !!text[task.id]?.trim());
  const { running } = useStopAndSend(task.id);
  const { state } = useRpcSession();
  const enterSends = usePreferences((preferences) => preferences.enterSends);
  const { steer, instead } = compose;
  const off = busy || state !== "ready";
  const variant = primary === "compose" ? "primary" : undefined;
  if (running)
    return (
      <Button type="submit" variant={variant} disabled>
        중단하고 보내는 중…
      </Button>
    );
  return (
    <>
      <Button type="submit" variant={variant} disabled={off || compose.state !== "open" || !written}>
        {compose.how === "queue" ? "전송 예약" : "보내기"} <Kbd keys={enterSends ? ["Enter"] : ["Ctrl", "Enter"]} />
      </Button>
      {steer !== undefined && (
        <PassingButton off={off} title={toolText(tool).steer} onClick={() => onSteer(steer)}>
          {steering ? "개입하는 중…" : "지금 개입"}
        </PassingButton>
      )}
      {instead !== undefined && (
        <PassingButton off={off} onClick={() => onInstead(instead)}>
          중단하고 보내기
        </PassingButton>
      )}
    </>
  );
}
