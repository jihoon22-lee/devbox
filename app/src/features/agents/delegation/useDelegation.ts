import { useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { RpcError } from "../../../rpc/client";
import type { AgentTask, ChatConversation, Delegation } from "../../../rpc/gen/rpc";
import { useRpcMutation, useRpcQuery } from "../../../rpc/query";
import { useRpc } from "../../../rpc/RpcProvider";
import { useAskFirst } from "../chat/useAskFirst";
import { choiceFor, type PairDraft } from "./pairs";

export function useDelegation(task: AgentTask, chat: ChatConversation) {
  const { id } = task;
  const qc = useQueryClient();
  const client = useRpc();
  const change = useRpcMutation("agents.set_delegation");
  const ask = useAskFirst();
  const [busy, setBusy] = useState(false);
  const sending = useRef(false);
  const [refusal, setRefusal] = useState<RpcError>();
  // A background read must never advance the version this form is allowed to replace.
  const [base, setBase] = useState<{ now: Delegation; generation: number; refreshed?: ChatConversation }>();
  // Only the first snapshot and an explicit conflict refresh can change this form.
  // Do not rescan earlier conversations for every unrelated agent event.
  const read = useRpcQuery("agents.delegation", { id }, { staleTime: 0, enabled: !base });
  if (!base && read.isFetchedAfterMount && read.isSuccess) setBase({ now: read.data, generation: chat.generation });
  const publish = (next: Delegation) =>
    qc.setQueryData<Delegation>(["agents.delegation", { id }], (old) =>
      old && old.version >= next.version ? old : next,
    );
  const save = async (enabled: boolean, pairs: PairDraft[]): Promise<boolean> => {
    if (!base || sending.current) return false;
    sending.current = true;
    setBusy(true);
    setRefusal(undefined);
    const request = {
      id,
      version: base.now.version,
      generation: base.generation,
      enabled,
      pairs: pairs.map(choiceFor),
    };
    try {
      const next = await ask.run("저장", (answers) => change.mutateAsync({ ...request, ...answers }));
      if (!next) return false;
      publish(next);
      return true;
    } catch (error) {
      const failure = error instanceof RpcError ? error : new RpcError("internal");
      if (failure.code === "agents.delegation_changed" || failure.code === "agents.chat_changed") {
        try {
          const refreshed =
            failure.code === "agents.chat_changed" ? await client.call("agents.conversation", { id }) : base.refreshed;
          // A global cache invalidation can cancel a refetch and revert it to
          // the prior version. Only use a direct answer to resolve a conflict.
          const latest = await client.call("agents.delegation", { id });
          publish(latest);
          setBase({ now: latest, generation: refreshed?.generation ?? base.generation, refreshed });
        } catch (refreshError) {
          setRefusal(refreshError instanceof RpcError ? refreshError : new RpcError("internal"));
          return false;
        }
      }
      setRefusal(failure);
      return false;
    } finally {
      sending.current = false;
      setBusy(false);
    }
  };
  return {
    now: base?.now,
    refreshed: base?.refreshed,
    save,
    busy,
    refusal: refusal ?? (!base ? (read.error ?? undefined) : undefined),
    dialogs: ask.dialogs,
  };
}
