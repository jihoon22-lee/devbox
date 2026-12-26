import { useRef, useState } from "react";
import type { AgentsError } from "../../../rpc/gen/rpc";
import { useRpc } from "../../../rpc/RpcProvider";
import { Button, Dialog } from "../../../ui";
import { shown } from "../chat/unseen";
import { failure, interruptChild } from "./childActions";

export type Seats = Extract<AgentsError, { code: "agents.seats_full" }>["detail"];
/** A refusal is final. Only another press of Send may use the seat that becomes available. */
export function SeatsDialog({ detail: { limit, running }, onClose }: { detail: Seats; onClose(): void }) {
  const client = useRpc();
  const cancel = useRef<HTMLButtonElement>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const stop = async (id: string) => {
    setBusy(true);
    setError("");
    try {
      await interruptChild(client, id, null);
      onClose();
    } catch (e) {
      setError(failure(e));
      setBusy(false);
    }
  };
  return (
    <Dialog
      open
      title="맡긴 작업 중단"
      description={
        "맡긴 작업은 함께 " +
        limit +
        "개까지 실행합니다. 지금 실행 중: " +
        running.map((t) => (t.id ? shown(t.title) : "준비하는 중")).join(", ")
      }
      onOpenChange={(open) => !open && !busy && onClose()}
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        cancel.current?.focus();
      }}
      footer={
        <Button ref={cancel} disabled={busy} onClick={onClose}>
          취소
        </Button>
      }
    >
      {running
        .filter((t) => t.id)
        .map((t) => (
          <Button key={t.id} disabled={busy} onClick={() => stop(t.id)}>
            {shown(t.title)} 중단
          </Button>
        ))}
      {error && <p role="alert">{error}</p>}
    </Dialog>
  );
}
