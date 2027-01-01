import { useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import { useRpcMutation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Banner, Button, ConfirmDialog } from "../../ui";
import { shown } from "../agents/chat/unseen";
import { listenerText, type Receipt, TerminationReceipt } from "./TerminationReceipt";

export type ProcessTarget = {
  pid: number;
  name: string;
  startTimeMs: number;
  listener?: { addr: string; port: number };
};
const MAX_RECEIPTS = 5;

function promptFor({ pid, startTimeMs, name, listener }: ProcessTarget) {
  const started = new Date(startTimeMs).toLocaleString("ko-KR");
  const where = listener ? ` · ${listenerText(listener)}` : "";
  return `PID ${pid} · 시작 시각 ${started} (${startTimeMs}ms)${where} · ${shown(name)}\n이 프로세스에 종료를 요청합니다. 저장하지 않은 작업을 잃을 수 있으며 되돌릴 수 없습니다.`;
}

export function useProcessTermination() {
  const qc = useQueryClient();
  const { client, state } = useRpcSession();
  const ready = state === "ready";
  const mutation = useRpcMutation("observe.kill");
  const [target, setTarget] = useState<ProcessTarget & { session: number }>();
  const [notice, setNotice] = useState<string>();
  const [receipts, setReceipts] = useState<Receipt[]>([]);
  const sequence = useRef(0);
  const active = useRef(false);
  const [busy, setBusy] = useState(false);
  const refresh = () =>
    Promise.all([
      qc.invalidateQueries({ queryKey: ["observe.port_list"] }),
      qc.invalidateQueries({ queryKey: ["observe.processes"] }),
    ]);
  const terminate = async () => {
    if (!target || active.current || client.state !== "ready" || target.session !== client.welcomeCount) return;
    active.current = true;
    setBusy(true);
    const snapshot = target;
    setTarget(undefined);
    setNotice(undefined);
    try {
      const { pid, name, startTimeMs, listener } = snapshot;
      const answer = await mutation.mutateAsync({
        pid,
        signal: "term",
        expect: { startTimeMs, ...(listener && { listener }) },
      });
      if (answer.pid !== pid || client.welcomeCount !== snapshot.session)
        throw new Error("Unexpected process identity");
      const receipt: Receipt = {
        key: ++sequence.current,
        pid,
        name,
        startTimeMs,
        listener,
        ports: answer.ports ?? null,
        bindings: answer.bindings,
      };
      // A second signal to one process supersedes only that request. A reused PID is a different process.
      setReceipts((before) =>
        [receipt, ...before.filter((item) => item.pid !== pid || item.startTimeMs !== startTimeMs)].slice(
          0,
          MAX_RECEIPTS,
        ),
      );
    } catch (error) {
      const code = error instanceof RpcError ? error.code : "internal";
      const reason =
        code === "observe.state_changed"
          ? snapshot.listener
            ? "프로세스나 포트 소유자가 바뀌었습니다. 갱신된 목록에서 대상을 다시 확인하세요."
            : "프로세스가 바뀌었습니다. 갱신된 목록에서 대상을 다시 확인하세요."
          : code === "observe.permission_denied"
            ? "이 프로세스를 종료할 권한이 없습니다. 본인 소유 프로세스만 종료할 수 있습니다."
            : "종료 요청을 확인하지 못했습니다. 목록을 새로 불러온 뒤 다시 확인하세요.";
      setNotice(`PID ${snapshot.pid} · 시작 ${snapshot.startTimeMs}ms · ${reason}`);
    } finally {
      await refresh();
      active.current = false;
      setBusy(false);
    }
  };
  return {
    request: (next: ProcessTarget) => {
      if (!active.current && client.state === "ready") {
        const { pid, name, startTimeMs, listener } = next;
        setTarget({ pid, name, startTimeMs, listener: listener && { ...listener }, session: client.welcomeCount });
      }
    },
    busy: busy || !ready,
    feedback: (
      <>
        {notice && <Banner tone="danger">{notice}</Banner>}
        {receipts.length === MAX_RECEIPTS && <p>최근 종료 요청 {MAX_RECEIPTS}건을 표시합니다.</p>}
        {receipts.map((receipt) => (
          <TerminationReceipt
            key={receipt.key}
            receipt={receipt}
            dismiss={() => setReceipts((all) => all.filter((item) => item.key !== receipt.key))}
          />
        ))}
        {target && ready && target.session === client.welcomeCount && (
          <ConfirmDialog
            open
            title="프로세스 종료"
            confirmLabel="종료"
            body={promptFor(target)}
            onCancel={() => setTarget(undefined)}
            onConfirm={() => void terminate()}
          />
        )}
      </>
    ),
  };
}
export function TerminateButton({
  target,
  busy,
  onRequest,
}: {
  target?: ProcessTarget;
  busy: boolean;
  onRequest: (target: ProcessTarget) => void;
}) {
  return (
    <Button
      size="sm"
      variant="danger"
      disabled={!target || busy}
      aria-label={target ? `PID ${target.pid} 종료` : "프로세스 종료 불가"}
      title={target ? undefined : "종료할 프로세스의 식별 정보를 확인할 수 없습니다."}
      onClick={() => target && onRequest(target)}
    >
      종료
    </Button>
  );
}
