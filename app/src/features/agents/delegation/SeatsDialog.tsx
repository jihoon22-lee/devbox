import { useRef, useState } from "react";
import type { AgentsError } from "../../../rpc/gen/rpc";
import { useRpc } from "../../../rpc/RpcProvider";
import { Button, Dialog } from "../../../ui";
import { asRpcError } from "../chat/submission";
import { shown } from "../chat/unseen";
import { ignoreHeld } from "../chat/useHeadSaid";
import { failure } from "./childActions";

export type Seats = Extract<AgentsError, { code: "agents.seats_full" }>["detail"];
/** A refusal is final. Only another press of Send may use the seat that becomes available. */
export function SeatsDialog({ detail: { limit, running }, onClose }: { detail: Seats; onClose(): void }) {
  const client = useRpc();
  const cancel = useRef<HTMLButtonElement>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [withdrawn, setWithdrawn] = useState<string[]>([]);
  const off = (id: string) => busy || withdrawn.includes(id);
  const changed = (id: string) => {
    setWithdrawn((old) => [...old, id]);
    setError("실행 중인 맡긴 작업이 바뀌었습니다. 창을 닫고 다시 확인하세요.");
    setBusy(false);
  };
  const stop = async ({ id, generation, stop: what }: Seats["running"][number]) => {
    if (off(id) || generation === undefined || !what) return;
    setBusy(true);
    setError("");
    try {
      const chat = await client.call("agents.conversation", { id });
      if (!chat.delegatedBy || chat.generation !== generation || chat.stopping !== null) return changed(id);
      if (what.type === "turn" ? chat.turn?.id !== what.turn : what.type !== "instruction" || chat.turn)
        return changed(id);
      await client.call("agents.interrupt", { id, generation, what });
      onClose();
    } catch (e) {
      const code = asRpcError(e).code;
      if (code === "agents.turn_over" || code === "agents.chat_changed") return changed(id);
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
        <Button
          ref={cancel}
          aria-disabled={busy || undefined}
          onKeyDown={ignoreHeld}
          onClick={() => !busy && onClose()}
        >
          취소
        </Button>
      }
    >
      {running
        .filter(
          (t) => t.id && t.generation !== undefined && (t.stop?.type === "turn" || t.stop?.type === "instruction"),
        )
        .map((t) => (
          <Button key={t.id} aria-disabled={off(t.id) || undefined} onKeyDown={ignoreHeld} onClick={() => stop(t)}>
            {shown(t.title)} 중단
          </Button>
        ))}
      {error && <p role="alert">{error}</p>}
    </Dialog>
  );
}
