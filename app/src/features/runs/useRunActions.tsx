import { useQueryClient } from "@tanstack/react-query";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import type {
  ContainerActionParams,
  ContainerInfo,
  Definition,
  DefinitionList,
  Run,
  RunOwner,
} from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { pacersOf, useRpcMutation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { readRuntimeList } from "../../rpc/runtimePages";
import { Banner, ConfirmDialog, useToasts } from "../../ui";
import { isProjectTrustError, useProjectTrust } from "../projects/useProjectTrust";
import { DefineDialog } from "./DefineDialog";
import { containerStateLabel } from "./dockerText";
import { ownerOf, projectOf } from "./owner";
import { requestRunStopUndo } from "./RunStopUndo";
import { liveRun } from "./runPresentation";

/** As long as the app waits for other reads before it gives up. */
const READ_MS = 5_000;

/** A definition read at the press, with what a delete has to say about it. */
interface Picked {
  projectId: string;
  label: string;
  definition: Definition;
  list: DefinitionList;
}

/** The actions of the run list. Each takes its owner from the row that was pressed, never from the scope. */
export function useRunActions(
  /** A run that a start or a restart made, and the one it follows, read at the click. */
  onRun: (run: Run, previousId?: string) => void,
  ownerLabel: (id: string) => string,
): {
  start(owner: RunOwner, id: string, previousId?: string): void;
  stop(run: Run, undoable?: boolean): void;
  restart(run: Run): void;
  edit(owner: RunOwner, id: string): void;
  remove(owner: RunOwner, id: string, run?: Run): void;
  containerAction(kind: "start" | "stop" | "restart", row: ContainerInfo): void;
  busy: boolean;
  feedback: ReactNode;
} {
  const qc = useQueryClient();
  const { client, generation } = useRpcSession();
  const start = useRpcMutation("runtime.start"),
    stop = useRpcMutation("runtime.stop"),
    restart = useRpcMutation("runtime.restart"),
    undefine = useRpcMutation("runtime.undefine");
  const container = useRpcMutation("runtime.container_action");
  // Not keyed by project: an approval that is open stays when the scope changes.
  const trust = useProjectTrust("runs");
  const [error, setError] = useState<RpcError>();
  const [notice, setNotice] = useState<string>();
  const [busy, setBusy] = useState(false);
  const active = useRef(false);
  const reading = useRef<AbortController>(undefined);
  useEffect(
    () => () => {
      reading.current?.abort();
      reading.current = undefined;
    },
    [],
  );
  const [confirm, setConfirm] = useState<Run>();
  const [editing, setEditing] = useState<Picked>();
  const [deleting, setDeleting] = useState<Picked>();
  const reload = () => {
    for (const pacer of pacersOf(qc, ["runtime.overview"])) pacer.now();
  };
  const refresh = (projectId: string | undefined, runId?: string) => {
    reload();
    return Promise.all([
      projectId !== undefined && qc.invalidateQueries({ queryKey: ["runtime.list", { projectId, cursor: null }] }),
      qc.invalidateQueries({ queryKey: runId ? ["runtime.get", { runId }] : ["runtime.get"] }),
    ]);
  };
  const withTrust = async (projectId: string | undefined, operation: () => Promise<Run>) => {
    try {
      return await operation();
    } catch (error) {
      if (!(error instanceof RpcError) || !isProjectTrustError(error) || projectId === undefined) throw error;
      if (!(await trust.ensure({ id: projectId, operation: "run", worktrees: [], agentId: null, worktree: null })))
        return undefined;
      // Exactly one retry after this approval. A second stale result is visible.
      return await operation();
    }
  };
  const fail = (failure: unknown) => setError(failure instanceof RpcError ? failure : new RpcError("internal"));
  const perform = async (operation: () => Promise<void>) => {
    if (active.current) return;
    active.current = true;
    setBusy(true);
    setError(undefined);
    setNotice(undefined);
    try {
      await operation();
    } catch (failure) {
      fail(failure);
    } finally {
      active.current = false;
      setBusy(false);
    }
  };
  // Reads the definition for a dialog. The buttons stay enabled, so the focus stays on the row.
  const pick = async (owner: RunOwner, id: string, open: (picked: Picked) => void) => {
    reading.current?.abort();
    const projectId = projectOf(owner);
    if (projectId === undefined) return;
    const label = ownerLabel(projectId);
    setError(undefined);
    setNotice(undefined);
    // Only the most recent choice may open a dialog or report an error.
    const abort = new AbortController();
    reading.current = abort;
    const limit = setTimeout(() => abort.abort(), READ_MS);
    try {
      const list = await readRuntimeList(client, { projectId, cursor: null }, abort.signal);
      if (reading.current !== abort) return;
      const definition = list.defs.find((row) => row.def.id === id);
      if (definition) open({ projectId, label, definition, list });
      else {
        setNotice("그사이 없어진 정의입니다. 목록을 다시 읽었습니다.");
        reload();
      }
    } catch (failure) {
      if (reading.current !== abort) return;
      if (abort.signal.aborted) setNotice("폴더가 제때 답하지 않았습니다.");
      else fail(failure);
    } finally {
      clearTimeout(limit);
      if (reading.current === abort) reading.current = undefined;
    }
  };
  const restartRun = (run: Run) =>
    perform(async () => {
      const projectId = projectOf(ownerOf(run));
      const result = await withTrust(projectId, () => restart.mutateAsync({ runId: run.id }));
      if (result) {
        onRun(result, run.id);
        await refresh(projectId, result.id);
      }
    });
  const stopRun = (run: Run, undoable: boolean) =>
    perform(async () => {
      const result = await stop.mutateAsync({ runId: run.id });
      useToasts.getState().push({
        tone: "info",
        title: `${run.defId} 중지됨`,
        ...(undoable && run.kind === "service" && liveRun(run)
          ? { undo: () => requestRunStopUndo({ run: result, client, generation }) }
          : {}),
      });
      await refresh(projectOf(ownerOf(run)), result.id);
    });
  const deleteDefinition = ({ projectId, definition }: Picked) =>
    perform(async () => {
      try {
        await undefine.mutateAsync({ projectId, id: definition.def.id, expected: definition });
      } catch (error) {
        if (
          error instanceof RpcError &&
          (error.code === "runtime.definition_changed" || error.code === "projects.trust_preview_stale")
        ) {
          await refresh(projectId);
        }
        throw error;
      }
      await refresh(projectId);
      useToasts.getState().push({ tone: "info", title: `${definition.def.id} 정의 삭제됨` });
    });
  const deleteBody = ({ label, definition, list }: Picked) => {
    const id = definition.def.id;
    const sourceText =
      definition.source === "projectFile"
        ? `.devbox/devbox.toml에서 ${id} 정의를 삭제합니다.`
        : `이 PC 저장소에서 ${id} 정의를 삭제합니다.`;
    const dependents = list.defs
      .filter((row) => (row.def.kind === "schedule" ? row.def.task === id : row.def.dependsOn.includes(id)))
      .map((row) => row.def.id);
    const parts = [label, sourceText];
    if (dependents.length > 0) parts.push(`참조 중인 항목: ${dependents.join(", ")}.`);
    if (list.shadowed.some((row) => row.def.id === id))
      parts.push("삭제하면 가려져 있던 이 PC 정의가 다시 적용됩니다.");
    parts.push("기존 실행 로그와 이미 실행 중인 프로세스는 유지됩니다.");
    return parts.join(" ");
  };
  const readContainers = () => qc.invalidateQueries({ queryKey: ["runtime.containers"] });
  // A refusal means that the list is old: it is read at once, whatever the reason.
  const act = async (params: ContainerActionParams) => {
    try {
      const result = await container.mutateAsync(params);
      await readContainers();
      return result;
    } catch (error) {
      void readContainers();
      throw error;
    }
  };
  /** What a refusal for a changed container adds: the state it is in now. */
  const stateNow = (failure: RpcError) => {
    const state = (failure.detail as { state?: unknown } | undefined)?.state;
    return failure.code === "runtime.container_changed" && typeof state === "string"
      ? ` 지금은 ${containerStateLabel(state)}입니다.`
      : "";
  };
  const containerAction = (kind: "start" | "stop" | "restart", row: ContainerInfo) =>
    void perform(async () => {
      const result = await act({ id: row.id, action: kind, expect: { state: row.state } });
      useToasts.getState().push({
        tone: "info",
        title: `${row.name} ${kind === "stop" ? "중지됨" : kind === "start" ? "시작됨" : "재시작됨"}`,
        ...(result.undo && kind === "stop"
          ? {
              undo: () =>
                void perform(async () => {
                  await act(result.undo!);
                }),
            }
          : {}),
      });
    });
  return {
    start: (owner, id, previousId) =>
      void perform(async () => {
        const projectId = projectOf(owner);
        if (projectId === undefined) return;
        const result = await withTrust(projectId, () => start.mutateAsync({ projectId, id, worktree: null }));
        if (result) {
          onRun(result, previousId);
          await refresh(projectId, result.id);
        }
      }),
    stop: (run, undoable = true) => {
      if (run.kind !== "service") setConfirm(run);
      else void stopRun(run, undoable);
    },
    restart: (run) => void restartRun(run),
    edit: (owner, id) => void pick(owner, id, setEditing),
    remove: (owner, id, run) => {
      if (run?.kind === "service" && liveRun(run)) {
        setNotice("실행 중인 서비스는 먼저 중지한 뒤 삭제해 주세요.");
        return;
      }
      void pick(owner, id, setDeleting);
    },
    containerAction,
    busy: busy || trust.pending,
    feedback: (
      <>
        {error && (
          <Banner tone="danger">
            {messageText(error.code, error.detail, error.diagnosticId)}
            {stateNow(error)}
          </Banner>
        )}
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
              void stopRun(run, false);
            }}
          />
        )}
        {editing && (
          <DefineDialog
            key={`${editing.projectId}/${editing.definition.def.id}`}
            projectId={editing.projectId}
            projectLabel={editing.label}
            definition={editing.definition}
            onClose={() => setEditing(undefined)}
            onSaved={reload}
          />
        )}
        {deleting && (
          <ConfirmDialog
            open
            title={`${deleting.definition.def.kind === "service" ? "서비스" : deleting.definition.def.kind === "schedule" ? "예약" : "작업"} 정의 삭제`}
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
