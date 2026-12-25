import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import type { RpcError } from "../../../rpc/client";
import { messageText } from "../../../rpc/messages";
import { asRpcError } from "./submission";

/**
 * A held Enter or Space presses a button again and again, also one that a closed dialog gave the focus back to, or one
 * that has just taken the place of another. A held Tab goes on.
 */
export const ignoreHeld = (event: KeyboardEvent) => {
  if (event.repeat && (event.key === "Enter" || event.key === " ")) event.preventDefault();
};

/**
 * What is said under a button of the head: why it cannot be pressed now, or why a press was not taken.
 * `blocked`: why it cannot be pressed now. `turn`: the one that runs.
 */
export function useHeadSaid(blocked: string | undefined, turn: string | undefined) {
  /** The reason a locked button was pressed for. */
  const [told, setTold] = useState<string>();
  const [refusal, setRefusal] = useState<RpcError>();
  // Not to come back by itself when the same reason holds again.
  if (told && told !== blocked) setTold(undefined);
  const before = useRef({ turn, blocked });
  useEffect(() => {
    const was = before.current;
    // A refusal is about the turn that ran then, or about why the button was locked. Not about a lock
    // that only now reaches the screen: the refusal may be the first word of it.
    if ((was.turn && was.turn !== turn) || (was.blocked && !blocked)) setRefusal(undefined);
    before.current = { turn, blocked };
  }, [turn, blocked]);
  return {
    text: told ?? (refusal && messageText(refusal.code, refusal.detail, refusal.diagnosticId)),
    /** A press of the locked button. */
    tell: () => {
      setRefusal(undefined);
      setTold(blocked);
    },
    attempt: async (run: () => Promise<unknown>) => {
      setTold(undefined);
      setRefusal(undefined);
      try {
        await run();
      } catch (failed) {
        setRefusal(asRpcError(failed));
      }
    },
  };
}
