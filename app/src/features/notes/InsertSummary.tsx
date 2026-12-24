import { useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import { messageText } from "../../rpc/messages";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button } from "../../ui";
import { startedHere } from "../../workbench/input";

/** The daemon chooses today's daily path and edits it through the existing lease/rewrite flow. */
export function InsertSummary({ onOpen }: { onOpen(path: string, show?: "behind"): void }) {
  const { client, state } = useRpcSession();
  const inFlight = useRef(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const insert = async () => {
    if (inFlight.current) return;
    inFlight.current = true;
    setBusy(true);
    setError(undefined);
    const stayed = startedHere();
    try {
      const result = await client.call("notes.insert_summary", { date: null });
      if (stayed()) onOpen(result.path);
      else onOpen(result.path, "behind");
    } catch (failure) {
      const e = failure instanceof RpcError ? failure : new RpcError("internal");
      setError(messageText(e.code, e.detail, e.diagnosticId));
    } finally {
      inFlight.current = false;
      setBusy(false);
    }
  };
  return (
    <span>
      <Button disabled={busy || state !== "ready"} onClick={() => void insert()}>
        오늘 일일 노트에 활동 넣기
      </Button>
      {busy && <span role="status">오늘 일일 노트에 활동을 넣는 중입니다…</span>}
      {error && <span role="alert">{error}</span>}
    </span>
  );
}
