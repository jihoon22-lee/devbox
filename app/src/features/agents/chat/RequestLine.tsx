import { createContext, type ReactNode, useContext, useLayoutEffect, useRef } from "react";
import { Button } from "../../../ui";
import s from "./Chat.module.css";
import type { Feed } from "./feed";
import { useList } from "./listHandle";
import { useConversation } from "./useFeed";

/** Goes to where the next instruction is written. */
export const ToComposerContext = createContext<() => void>(() => {});

function Show({ onPress }: { onPress(): void }) {
  const button = useRef<HTMLButtonElement>(null);
  const toComposer = useContext(ToComposerContext);
  useLayoutEffect(() => {
    const el = button.current;
    // Runs while the button is still in the document.
    return () => {
      if (el && document.activeElement === el) toComposer();
    };
  }, [toComposer]);
  return (
    <Button ref={button} size="sm" onClick={onPress}>
      요청 보기
    </Button>
  );
}

/** How many requests wait, with the way to each of them in turn. */
export function RequestLine({ feed }: { feed: Feed }): ReactNode {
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
      {requests.length > 0 && <Show onPress={show} />}
    </div>
  );
}
