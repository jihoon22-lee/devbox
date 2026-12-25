import { type ReactNode, useEffect, useState } from "react";
import { usePageVisible } from "../../../shell/visibility";
import { usePane } from "../../../workbench/pane";
import s from "./Chat.module.css";
import type { Feed } from "./feed";
import { useList } from "./listHandle";
import { requestHandled, useDueRequest } from "./requested";

/** Goes to the request whose notice was pressed. One that is over is said to be, and no other is gone to. */
export function RequestedLine({ feed }: { feed: Feed }): ReactNode {
  const { id } = feed;
  const requested = useDueRequest(id);
  const visible = usePageVisible();
  const { holdsFocus } = usePane();
  const list = useList();
  const [over, setOver] = useState(false);
  useEffect(() => {
    // Nothing is read for a window nobody sees.
    if (!requested || !visible) return;
    const { position, version } = requested;
    let dropped = false;
    // What is known may be older than the notice.
    void feed.restate().then((read) => {
      if (dropped || !read) return;
      const waits = !!feed.conversation()?.requests.includes(position);
      requestHandled(id, version);
      setOver(!waits);
      // A user who went on to a field meanwhile stays there.
      void list.jump(position, waits && holdsFocus() ? "box" : "row");
    });
    return () => {
      dropped = true;
    };
  }, [requested, visible, feed, id, list, holdsFocus]);
  useEffect(() => {
    if (!over) return;
    const clear = () => setOver(false);
    window.addEventListener("pointerdown", clear, true);
    window.addEventListener("keydown", clear, true);
    return () => {
      window.removeEventListener("pointerdown", clear, true);
      window.removeEventListener("keydown", clear, true);
    };
  }, [over]);
  return <div role="status">{over && <p className={s.permission}>알림의 요청은 이미 끝났습니다</p>}</div>;
}
