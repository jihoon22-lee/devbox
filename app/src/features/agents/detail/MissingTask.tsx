import { invoke } from "@tauri-apps/api/core";
import { type ReactNode, useState } from "react";
import type { RpcError } from "../../../rpc/client";
import { useRpcQuery } from "../../../rpc/query";
import { Button, EmptyState } from "../../../ui";
import { closeTargets } from "../../../workbench/open";
import { usePane } from "../../../workbench/pane";
import { targetKey } from "../../../workbench/target";
import { QueryError } from "./QueryError";

/** Why the task `id` cannot be shown. Its tab stays until the user closes it: the layout is theirs. */
export function MissingTask({
  confirmed,
  popout,
  id,
  query,
}: {
  confirmed?: boolean;
  popout?: boolean;
  id: string;
  query: { error: RpcError | null; refetch: () => Promise<unknown> };
}): ReactNode {
  const { key } = usePane();
  const gone = confirmed || query.error?.code === "agents.not_found";
  const deleted = useRpcQuery("agents.deleted", { ids: [id] }, { enabled: gone && !confirmed });
  const [failed, setFailed] = useState(false);
  const close =
    gone &&
    (popout ? (
      <>
        {failed && <p role="alert">창을 닫지 못했습니다.</p>}
        <Button
          onClick={() => {
            if ("__TAURI_INTERNALS__" in window) void invoke("agent_popout_close").catch(() => setFailed(true));
            else window.close();
          }}
        >
          {failed ? "다시 시도" : "닫기"}
        </Button>
      </>
    ) : (
      key && <Button onClick={() => void closeTargets([targetKey({ kind: "agent", id })])}>닫기</Button>
    ));
  if (confirmed || (gone && deleted.data?.ids.includes(id)))
    return <EmptyState title="기록을 지운 작업입니다." action={close} />;
  return (
    <>
      <QueryError query={query} />
      {close}
    </>
  );
}
