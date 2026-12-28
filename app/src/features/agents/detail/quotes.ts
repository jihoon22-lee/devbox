import { useLayoutEffect, useRef, useState } from "react";
import type { Methods } from "../../../rpc/gen/rpc";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { isInvalidationPending } from "../../../rpc/revisions";
import { INPUT_BYTES } from "../limits";
import type { AgentTask } from "../model";
import { appendQuote } from "./drafts";
import { writing } from "./writing";

/**
 * Adds `text` to the end of the task's draft, one blank line after what is there. Nothing is sent.
 * The drafts alone do not know whether the task is still open: the caller says "closed" before it calls.
 */
export function addQuote(agentId: string, text: string) {
  return appendQuote(
    agentId,
    text,
    (next) => new TextEncoder().encode(next).length <= INPUT_BYTES,
    (before, body) => {
      const gap = !before || before.endsWith("\n\n") ? "" : before.endsWith("\n") ? "\n" : "\n\n";
      return before + gap + body;
    },
  );
}

/** Both pickers may wait behind another window. Recheck the preview and the chosen task inside the lock. */
export function useQuoteInsertion(target: AgentTask | undefined, quote: object | undefined, onClose: () => void) {
  const { client, qc } = useRpcSession();
  const connection = client.welcomeCount;
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  const current = useRef({ target, quote });
  useLayoutEffect(() => {
    current.current = { target, quote };
    return () => {
      current.current = { target: undefined, quote: undefined };
    };
  }, [target, quote]);
  const close = () => {
    current.current = { target: undefined, quote: undefined };
    onClose();
  };
  async function insert<T extends string>(put: (task: AgentTask) => T) {
    if (pending.current || !target || !quote) return;
    const valid = () =>
      current.current.target?.id === target.id &&
      current.current.quote === quote &&
      client.state === "ready" &&
      client.welcomeCount === connection;
    if (!valid()) return;
    pending.current = true;
    setBusy(true);
    try {
      const result = await writing(() => {
        if (!valid()) return null;
        // The cache may have changed before React paints the new list.
        const key = ["agents.list", { includeClosedHours: 24 }];
        const latest = qc.getQueryState<Methods["agents.list"]["result"]>(key);
        if (
          isInvalidationPending(qc, key) ||
          (latest && (latest.status !== "success" || latest.fetchStatus !== "idle" || latest.isInvalidated))
        )
          return null;
        const task = latest ? latest.data?.items.find((item) => item.id === target.id) : current.current.target;
        if (!task || task.state === "closed") return { task: target, answer: "closed" as const };
        return { task, answer: put(task) };
      });
      if (valid() && result !== null) return result ?? { task: target, answer: "storage" as const };
    } finally {
      pending.current = false;
      setBusy(false);
    }
  }
  return { busy, close, insert };
}
