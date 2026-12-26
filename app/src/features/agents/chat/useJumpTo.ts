// The row that a found line of a past conversation leads to, until the conversation went there. In this window's
// memory only.
import { useEffect } from "react";
import { create } from "zustand";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { usePageVisible } from "../../../shell/visibility";
import type { Feed } from "./feed";
import { useList } from "./listHandle";
import { useFeedStatus } from "./useFeed";

interface Jump {
  task: string;
  position: number;
}
/** Only the last one that was asked for: a user who pressed another line does not want the one before any more. */
const useStore = create<{ jump?: Jump }>(() => ({}));

export function jumpTo(task: string, position: number): void {
  useStore.setState({ jump: { task, position } });
}
/** Another task is looked at: a later look at the one before is no way to its row. */
export const forgetJump = (): void => useStore.setState({ jump: undefined });

/** What is still to be gone to in the conversation of `task`. */
export const useJump = (task: string): Jump | undefined =>
  useStore(({ jump }) => (jump?.task === task ? jump : undefined));

/** Goes there once the list of the conversation is drawn. In a `ListProvider`. */
export function useJumpTo(feed: Feed): void {
  const jump = useJump(feed.id);
  const { state } = useRpcSession();
  const visible = usePageVisible();
  const list = useList();
  // Earlier the list would take all that is read first for what came after the reader left its end.
  const { loading, error } = useFeedStatus(feed);
  const ready = state === "ready" && visible && !loading && !error;
  useEffect(() => {
    if (!jump || !ready) return;
    let dropped = false;
    const go = async () => {
      // The jump draws the list at once, which it cannot do while this drawing is being finished.
      await Promise.resolve();
      if (dropped) return;
      const found = await list.jump(jump.position, "row");
      // Not read is not gone: it is tried again once the error is over.
      if (dropped || (!found && feed.status().error)) return;
      if (useStore.getState().jump === jump) forgetJump();
    };
    void go();
    return () => {
      dropped = true;
    };
  }, [jump, ready, feed, list]);
}
