import { useEffect, useRef, useState } from "react";
import type { RpcError } from "../../../rpc/client";
import { messageText } from "../../../rpc/messages";
import { asRpcError } from "./submission";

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
  const running = useRef(turn);
  useEffect(() => {
    // A refusal is about the turn that ran then.
    if (running.current && running.current !== turn) setRefusal(undefined);
    running.current = turn;
  }, [turn]);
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
