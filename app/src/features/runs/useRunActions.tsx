import { useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import type { ContainerInfo, Definition, Run } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { useRpcMutation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Banner, ConfirmDialog, useToasts } from "../../ui";
import { isProjectTrustError, useProjectTrust } from "../projects/useProjectTrust";
import { requestRunStopUndo } from "./RunStopUndo";
import { liveRun } from "./runPresentation";
export function useRunActions(
  projectId: string,
  /** A run that a start or a restart made, and the one it follows, read at the click. */
  onRun: (run: Run, previousId?: string) => void,
  options?: {
    definitions?: Definition[];
    shadowed?: Definition[];
    runs?: Run[];
  },
) {
  const qc = useQueryClient();
  const { client, generation } = useRpcSession();
  const start = useRpcMutation("runtime.start"),
    stop = useRpcMutation("runtime.stop"),
    restart = useRpcMutation("runtime.restart"),
    undefine = useRpcMutation("runtime.undefine");
  const container = useRpcMutation("runtime.container_action");
  const trust = useProjectTrust(`runs:${projectId}`);
  const [error, setError] = useState<RpcError>();
  const [notice, setNotice] = useState<string>();
  const [busy, setBusy] = useState(false);
  const active = useRef(false);
  const [confirm, setConfirm] = useState<Run>();
  const [deleting, setDeleting] = useState<Definition>();
  const refresh = (runId?: string) =>
    Promise.all([
      qc.invalidateQueries({ queryKey: ["runtime.list", { projectId, cursor: null }] }),
      qc.invalidateQueries({ queryKey: runId ? ["runtime.get", { runId }] : ["runtime.get"] }),
      qc.invalidateQueries({ queryKey: ["runtime.schedules", { projectId }] }),
    ]);
  const withTrust = async (operation: () => Promise<Run>) => {
    try {
      return await operation();
    } catch (error) {
      if (!(error instanceof RpcError) || !isProjectTrustError(error)) throw error;
      if (!(await trust.ensure({ id: projectId, operation: "run", worktrees: [], agentId: null, worktree: null })))
        return undefined;
      // Exactly one retry after this approval. A second stale result is visible.
      return await operation();
    }
  };
  const perform = async (operation: () => Promise<void>) => {
    if (active.current) return;
    active.current = true;
    setBusy(true);
    setError(undefined);
    setNotice(undefined);
    try {
      await operation();
    } catch (failure) {
      setError(failure instanceof RpcError ? failure : new RpcError("internal"));
    } finally {
      active.current = false;
      setBusy(false);
    }
  };
  const restartRun = (run: Run) =>
    perform(async () => {
      const result = await withTrust(() => restart.mutateAsync({ runId: run.id }));
      if (result) {
        onRun(result, run.id);
        await refresh(result.id);
      }
    });
  const stopRun = (run: Run, undoable = true) =>
    perform(async () => {
      const result = await stop.mutateAsync({ runId: run.id });
      useToasts.getState().push({
        tone: "info",
        title: `${run.defId} 중지됨`,
        ...(undoable && run.kind === "service" && liveRun(run)
          ? { undo: () => requestRunStopUndo({ run: result, client, generation }) }
          : {}),
      });
      await refresh(result.id);
    });
  const action = (kind: "start" | "stop" | "restart", definition: Definition, run?: Run) => {
    if (kind === "stop" && run) {
      if (run.kind !== "service") setConfirm(run);
      else void stopRun(run);
    } else if (kind === "restart" && run) void restartRun(run);
    else if (kind === "start") {
      const id = definition.def.kind === "schedule" ? definition.def.task : definition.def.id;
      const previous = options?.runs?.find((row) => row.defId === id)?.id;
      void perform(async () => {
        const result = await withTrust(() => start.mutateAsync({ projectId, id, worktree: null }));
        if (result) {
          onRun(result, previous);
          await refresh(result.id);
        }
      });
    }
  };
  const requestDelete = (definition: Definition, run?: Run) => {
    if (definition.def.kind === "service" && liveRun(run)) {
      setNotice("실행 중인 서비스는 먼저 중지한 뒤 삭제해 주세요.");
      return;
    }
    setNotice(undefined);
    setDeleting(definition);
  };
  const deleteDefinition = (definition: Definition) =>
    perform(async () => {
      try {
        await undefine.mutateAsync({ projectId, id: definition.def.id, expected: definition });
      } catch (error) {
        if (
          error instanceof RpcError &&
          (error.code === "runtime.definition_changed" || error.code === "projects.trust_preview_stale")
        ) {
          await refresh();
        }
        throw error;
      }
      await refresh();
      useToasts.getState().push({ tone: "info", title: `${definition.def.id} 정의 삭제됨` });
    });
  const deleteBody = (definition: Definition) => {
    const id = definition.def.id;
    const sourceText =
      definition.source === "projectFile"
        ? `.devbox/devbox.toml에서 ${id} 정의를 삭제합니다.`
        : `이 PC 저장소에서 ${id} 정의를 삭제합니다.`;
    const dependents = (options?.definitions ?? [])
      .filter((row) => (row.def.kind === "schedule" ? row.def.task === id : row.def.dependsOn.includes(id)))
      .map((row) => row.def.id);
    const hasShadowed = (options?.shadowed ?? []).some((row) => row.def.id === id);
    const parts = [sourceText];
    if (dependents.length > 0) parts.push(`참조 중인 항목: ${dependents.join(", ")}.`);
    if (hasShadowed) parts.push("삭제하면 가려져 있던 이 PC 정의가 다시 적용됩니다.");
    parts.push("기존 실행 로그와 이미 실행 중인 프로세스는 유지됩니다.");
    return parts.join(" ");
  };
  const containerAction = (kind: "start" | "stop" | "restart", row: ContainerInfo) =>
    void perform(async () => {
      if (kind === "stop" && row.state !== "running") return;
      const result = await container.mutateAsync({ id: row.id, action: kind, expect: { state: row.state } });
      await qc.invalidateQueries({ queryKey: ["runtime.containers"] });
      useToasts.getState().push({
        tone: "info",
        title: `${row.name} ${kind === "stop" ? "중지됨" : kind === "start" ? "시작됨" : "재시작됨"}`,
        ...(result.undo && kind === "stop"
          ? {
              undo: () =>
                void perform(async () => {
                  await container.mutateAsync(result.undo!);
                  await qc.invalidateQueries({ queryKey: ["runtime.containers"] });
                }),
            }
          : {}),
      });
    });
  return {
    action,
    // Undo restarts from the definition, so a run whose definition is gone has none.
    stopOrphan: (run: Run) => void stopRun(run, false),
    requestDelete,
    containerAction,
    busy: busy || trust.pending,
    feedback: (
      <>
        {error && <Banner tone="danger">{messageText(error.code, error.detail, error.diagnosticId)}</Banner>}
        {notice && <Banner tone="warn">{notice}</Banner>}
        {trust.notice && <Banner tone="warn">{trust.notice}</Banner>}
        {trust.dialog}
        {confirm && (
          <ConfirmDialog
            open
            title={`${confirm.defId} 작업 중지`}
            body={`이 실행의 프로세스를 중지합니다. 되돌릴 수 없습니다. 실행 ID ${confirm.id}`}
            confirmLabel={`${confirm.defId} 중지`}
            onCancel={() => setConfirm(undefined)}
            onConfirm={() => {
              const run = confirm;
              setConfirm(undefined);
              void stopRun(run);
            }}
          />
        )}
        {deleting && (
          <ConfirmDialog
            open
            title={`${deleting.def.kind === "service" ? "서비스" : deleting.def.kind === "schedule" ? "예약" : "작업"} 정의 삭제`}
            body={deleteBody(deleting)}
            confirmLabel="삭제"
            onCancel={() => setDeleting(undefined)}
            onConfirm={() => {
              const target = deleting;
              setDeleting(undefined);
              void deleteDefinition(target);
            }}
          />
        )}
      </>
    ),
  };
}
