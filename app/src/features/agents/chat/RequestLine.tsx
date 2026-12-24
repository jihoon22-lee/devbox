import { type ReactNode, useRef } from "react";
import { useRpcSession } from "../../../rpc/RpcProvider";
import type { AgentTask } from "../model";
import s from "./Chat.module.css";
import type { Feed } from "./feed";
import { useList } from "./listHandle";
import { PassingButton } from "./toComposer";
import { useChatStatus } from "./useChatStatus";
import { useConversation } from "./useFeed";

/** How many requests wait, with the way to each of them in turn. */
export function RequestLine({ task, feed }: { task: AgentTask; feed: Feed }): ReactNode {
  const { primary } = useChatStatus(feed, task);
  const { state } = useRpcSession();
  const requests = useConversation(feed, (now) => now.requests) ?? [];
  const list = useList();
  const last = useRef(-1);
  const show = () => {
    last.current = requests.find((position) => position > last.current) ?? requests[0]!;
    void list.jump(last.current, "box");
  };
  return (
    <div className={requests.length ? s.waiting : undefined}>
      {/* There before its words are: not every screen reader reads a box that comes with them. */}
      <span role="status">{requests.length > 0 && `답을 기다리는 요청 ${requests.length}개`}</span>
      {requests.length > 0 && (
        <PassingButton
          size="sm"
          variant={primary === "request" ? "primary" : undefined}
          off={state !== "ready"}
          onClick={show}
        >
          요청 보기
        </PassingButton>
      )}
    </div>
  );
}
