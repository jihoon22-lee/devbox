import type { RpcError } from "../../rpc/client";
import { mainWindow } from "../../shell/mainWindow";
import { openMain } from "../../shell/openMain";
import { Button } from "../../ui";
import { openTarget } from "../../workbench/open";

export function FailureLog({ error }: { error: RpcError }) {
  if (error.code !== "runtime.dependency_failed" && error.code !== "runtime.not_ready") return null;
  const detail = error.detail as { run_id?: unknown; runId?: unknown; attempt_id?: unknown } | undefined;
  const id = detail?.run_id ?? detail?.runId;
  if (typeof id !== "string" || !/^[a-zA-Z0-9_-]{1,128}$/.test(id)) return null;
  return (
    <>
      <Button size="sm" onClick={() => (mainWindow() ? openTarget({ kind: "run", id }) : openMain({ run: id }))}>
        실패 지점 로그 열기
      </Button>
      {typeof detail?.attempt_id === "string" && <span>시도 {detail.attempt_id}</span>}
    </>
  );
}
