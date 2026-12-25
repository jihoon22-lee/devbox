import type { ReactNode } from "react";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Kbd } from "../../../ui";
import { usePreferences } from "../../settings/preferences";
import { useDrafts } from "../detail/drafts";
import type { AgentTask } from "../model";
import { reservedOf } from "./chatStatus";
import type { Feed } from "./feed";
import { useParts } from "./parts/parts";
import { useStopAndSend } from "./stopAndSend";
import { PassingButton } from "./toComposer";
import { toolText } from "./toolText";
import { useChatStatus } from "./useChatStatus";
import { useConversation } from "./useFeed";
import type { SendHow } from "./useSend";

/**
 * What can be done with the text that is written, as `chatStatus` says. The first button submits the form, which is
 * the same as the key: its name says what a press does.
 */
export function SendButtons({
  task,
  feed,
  busy,
  sending,
  checkingQuotes,
  onSteer,
  onInstead,
}: {
  task: AgentTask;
  feed: Feed;
  /** An instruction is on its way. */
  busy: boolean;
  /** Which way: the button that was pressed says so. */
  sending?: SendHow;
  checkingQuotes?: boolean;
  /** Both are called with the turn that was on screen. */
  onSteer(turn: string): void;
  onInstead(turn: string): void;
}): ReactNode {
  const { compose, primary } = useChatStatus(feed, task);
  const tool = useConversation(feed, (now) => now.tool) ?? "";
  const commented = useParts((state) => state.parts[task.id]?.quotes.some((q) => q.note.trim()));
  const written = useDrafts(({ text }) => !!text[task.id]?.trim()) || commented;
  const { running } = useStopAndSend(task.id);
  const { state } = useRpcSession();
  const enterSends = usePreferences((preferences) => preferences.enterSends);
  const { steer, instead } = compose;
  const held = useConversation(feed, ({ queue }) => (queue.paused === null ? 0 : reservedOf(queue).length)) ?? 0;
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
      <Button
        type="submit"
        variant={variant}
        disabled={!checkingQuotes && !compose.reason && (off || compose.state !== "open" || !written)}
        aria-disabled={checkingQuotes || compose.reason ? true : undefined}
        onClick={(event) => {
          if (checkingQuotes || compose.reason) event.preventDefault();
        }}
        title={compose.how === "send" && held ? `멈춰 있는 전송 예약 ${held}개보다 먼저 보냅니다` : undefined}
      >
        {checkingQuotes ? (
          "인용을 확인하는 중…"
        ) : sending === "send" ? (
          "보내는 중…"
        ) : sending === "queue" ? (
          "전송 예약하는 중…"
        ) : (
          <>
            {compose.how === "queue" ? "전송 예약" : "보내기"} <Kbd keys={enterSends ? ["Enter"] : ["Ctrl", "Enter"]} />
          </>
        )}
      </Button>
      {/* There before anything is written: buttons that come with the first letter would make the box narrower. */}
      {steer !== undefined && (
        <PassingButton
          off={off || !written || !!compose.reason}
          title={toolText(tool).steer}
          onClick={() => onSteer(steer)}
        >
          {typeof sending === "object" ? "개입하는 중…" : "지금 개입"}
        </PassingButton>
      )}
      {instead !== undefined && (
        <PassingButton off={off || !written || !!compose.reason} onClick={() => onInstead(instead)}>
          중단하고 보내기
        </PassingButton>
      )}
    </>
  );
}
