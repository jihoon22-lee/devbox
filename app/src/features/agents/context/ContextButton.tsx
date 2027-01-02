import { useState } from "react";
import { useStore } from "zustand";
import type { RpcClient } from "../../../rpc/client";
import type { ContextSource } from "../../../rpc/gen/rpc";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button } from "../../../ui";
import { composing } from "../../../workbench/input";
import type { AgentTask } from "../model";
import { collect, shelf, showContext } from "./shelf";

export function ContextButton({ task, projectId }: { task?: AgentTask; projectId?: string }) {
  const { client, state } = useRpcSession();
  const count = useStore(shelf(client), (s) => s.items.length);
  return (
    <Button
      size="sm"
      disabled={state !== "ready"}
      onClick={() => {
        if (!composing()) showContext(client, { task: task?.id, projectId: task?.projectId ?? projectId });
      }}
    >
      참고 자료{count ? ` · ${count}` : ""}
    </Button>
  );
}
export function CollectButton({
  read,
  disabled,
  after,
  label = "참고 자료에 담기",
}: {
  read: (client: RpcClient) => Promise<ContextSource>;
  disabled?: boolean;
  after?: () => void;
  label?: string;
}) {
  const { client, state } = useRpcSession();
  const [pending, setPending] = useState(false);
  const add = async () => {
    if (pending || composing()) return;
    setPending(true);
    try {
      if (await collect(client, () => read(client))) after?.();
    } finally {
      setPending(false);
    }
  };
  return (
    <Button size="sm" disabled={disabled || pending || state !== "ready"} onClick={() => void add()}>
      {pending ? "확인 중…" : label}
    </Button>
  );
}
