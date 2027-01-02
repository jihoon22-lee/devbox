import { useQueryClient } from "@tanstack/react-query";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { useStore } from "zustand";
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
import { Banner, Button, ConfirmDialog, Dialog, useToasts } from "../../ui";
import { isProjectTrustError, useProjectTrust } from "../projects/useProjectTrust";
import { DefineDialog } from "./DefineDialog";
import { dependentsOf, keptBy } from "./dependents";
import { containerStateLabel } from "./dockerText";
import { FailureLog } from "./FailureLog";
import { ownerKey } from "./overview";
import { ownedBy, ownerOf, projectOf } from "./owner";
import { RunActionRecovery } from "./RunActionRecovery";
import { requestRunStopUndo } from "./RunStopUndo";
import { kindLabel, liveRun } from "./runPresentation";
import { type RunAction, type RunFailure, runRequests } from "./runRequests";
import { ScheduleReview } from "./ScheduleReview";

/** As long as the app waits for other reads before it gives up. */
const READ_MS = 5_000;

/** A lookup confirms a past change. It cannot describe the current state or start an undo window. */
function previousSuccess(name: string, action: string) {
  useToasts.getState().push({
    tone: "info",
    title: `‘${name}’ ${action} · 이전 요청이 성공한 것을 확인했습니다.`,
    body: "목록에서 현재 상태를 확인해 주세요.",
  });
}

/** A definition read at the press, with what a delete has to say about it. */
interface Picked {
  owner: RunOwner;
  label: string;
  definition: Definition;
  list: DefinitionList;
}

/** What a refusal for a changed container adds: the state it is in now. */
function stateNow(failure: RpcError): string {
  const state = (failure.detail as { state?: unknown } | undefined)?.state;
  return failure.code === "runtime.container_changed" && typeof state === "string"
    ? ` 지금은 ${containerStateLabel(state)}입니다.`
    : "";
}

/** The step a refusal for its folder names: the pressed definition, or one it depends on. */
function movedStep({ code, detail }: RpcError, owner?: RunOwner): RunFailure["moved"] {
  const id = (detail as { id?: unknown } | undefined)?.id;
  return code === "runtime.folder_changed" && owner && typeof id === "string" ? { owner, id } : undefined;
}

function deleteBody({ label, definition, list }: Picked): string {
  const id = definition.def.id;
  const sourceText =
    definition.source === "projectFile"
      ? `.devbox/devbox.toml에서 ${id} 정의를 삭제합니다.`
      : `이 PC 저장소에서 ${id} 정의를 삭제합니다.`;
  const dependents = dependentsOf(list.defs, id).map((row) => row.def.id);
  const parts = [label, sourceText];
  if (dependents.length > 0) parts.push(`참조 중인 항목: ${dependents.join(", ")}.`);
  if (list.shadowed.some((row) => row.def.id === id)) parts.push("삭제하면 가려져 있던 이 PC 정의가 다시 적용됩니다.");
  parts.push("기존 실행 로그와 이미 실행 중인 프로세스는 유지됩니다.");
  return parts.join(" ");
}

/** Deleting `picked`, or what has to go first: the daemon keeps what another definition needs. */
function DeleteDialog({
  picked,
  onClose,
  onDelete,
}: {
  picked: Picked;
  onClose: () => void;
  onDelete: () => void;
}): ReactNode {
  const { def } = picked.definition;
  const title = `${kindLabel[def.kind]} 정의 삭제`;
  const kept = keptBy(picked.list, def.id).map((row) => `${kindLabel[row.def.kind]} ‘${row.def.id}’`);
  if (kept.length > 0)
    return (
      <Dialog
        open
        title={title}
        description={`‘${def.id}’ 정의는 지금 삭제할 수 없습니다. 이 정의를 쓰는 항목을 먼저 바꾸거나 삭제해 주세요: ${kept.join(", ")}.`}
        onOpenChange={(open) => !open && onClose()}
        footer={<Button onClick={onClose}>닫기</Button>}
      />
    );
  return (
    <ConfirmDialog
      open
      title={title}
      body={deleteBody(picked)}
      confirmLabel="삭제"
      onCancel={onClose}
      onConfirm={onDelete}
    />
  );
}

/** The actions of the run list. Each takes its owner from the row that was pressed, never from the scope. */
export function useRunActions(
  ownerLabel: (id: string) => string,
  /** A run that a start or a restart made, and the one it follows, read at the click. */
  onRun: (run: Run, previousId?: string) => void,
): {
  start(owner: RunOwner, id: string, previousId?: string): void;
  stop(run: Run, undoable?: boolean): void;
  restart(run: Run): void;
  edit(owner: RunOwner, id: string): void;
  /** Personal schedules alone are confirmed one by one. */
  review(id: string): void;
  remove(owner: RunOwner, id: string, run?: Run): void;
  containerAction(kind: "start" | "stop" | "restart", row: ContainerInfo): void;
  busy: boolean;
  feedback: ReactNode;
} {
  const qc = useQueryClient();
  const { client, generation } = useRpcSession();
  const requests = runRequests(client);
  const { busy, failed } = useStore(requests.state);
  const start = useRpcMutation("runtime.start", requests.retained),
    stop = useRpcMutation("runtime.stop", requests.retained),
    restart = useRpcMutation("runtime.restart", requests.retained),
    undefine = useRpcMutation("runtime.undefine", requests.retained);
  const container = useRpcMutation("runtime.container_action", requests.retained);
  // Not keyed by project: an approval that is open stays when the scope changes.
  const trust = useProjectTrust("runs");
  const [notice, setNotice] = useState<string>();
  const mounted = useRef(true);
  const reading = useRef<AbortController>(undefined);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      reading.current?.abort();
      reading.current = undefined;
    };
  }, []);
  const [confirm, setConfirm] = useState<Run>();
  const [editing, setEditing] = useState<Picked>();
  const [deleting, setDeleting] = useState<Picked>();
  const [reviewing, setReviewing] = useState<string>();
  const reload = () => {
    for (const pacer of pacersOf(qc, ["runtime.overview"])) pacer.now();
  };
  const refresh = (owner: RunOwner, runId?: string) => {
    reload();
    return Promise.all([
      qc.invalidateQueries({ queryKey: ["runtime.list", { ...ownedBy(owner), cursor: null }] }),
      qc.invalidateQueries({ queryKey: runId ? ["runtime.get", { runId }] : ["runtime.get"] }),
    ]);
  };
  /** Only a project has commands to approve. */
  const withTrust = async (owner: RunOwner, operation: () => Promise<Run>) => {
    const projectId = projectOf(owner);
    try {
      return await operation();
    } catch (error) {
      if (!mounted.current || !(error instanceof RpcError) || !isProjectTrustError(error) || projectId === undefined)
        throw error;
      if (!(await trust.ensure({ id: projectId, operation: "run", worktrees: [], agentId: null, worktree: null })))
        return undefined;
      // Exactly one retry after this approval. A second stale result is visible.
      return await operation();
    }
  };
  const fail = (failure: unknown, owner?: RunOwner, action?: RunAction) => {
    const error = failure instanceof RpcError ? failure : new RpcError("internal");
    requests.state.setState({
      failed: { error, moved: movedStep(error, owner), action: error.code === "result_unknown" ? action : undefined },
    });
  };
  const perform = async (action: RunAction, operation: (previous?: RunAction) => Promise<void>) => {
    const request = requests.begin(action);
    if (!request) return;
    setNotice(undefined);
    try {
      await operation(request.previous);
    } catch (failure) {
      fail(failure, action.kind === "start" || action.kind === "restart" ? action.owner : undefined, action);
    } finally {
      request.finish();
    }
  };
  // Reads the definition for a dialog. The buttons stay enabled, so the focus stays on the row.
  const pick = async (owner: RunOwner, id: string, open: (picked: Picked) => void) => {
    reading.current?.abort();
    const projectId = projectOf(owner);
    const label = projectId === undefined ? "개인" : ownerLabel(projectId);
    requests.state.setState({ failed: undefined });
    setNotice(undefined);
    // Only the most recent choice may open a dialog or report an error.
    const abort = new AbortController();
    reading.current = abort;
    const limit = setTimeout(() => abort.abort(), READ_MS);
    try {
      const list = await readRuntimeList(client, { ...ownedBy(owner), cursor: null }, abort.signal);
      if (reading.current !== abort) return;
      const definition = list.defs.find((row) => row.def.id === id);
      if (definition) open({ owner, label, definition, list });
      else {
        setNotice("그사이 없어진 정의입니다. 목록을 다시 읽었습니다.");
        reload();
      }
    } catch (failure) {
      if (reading.current !== abort) return;
      if (abort.signal.aborted) setNotice("폴더가 제때 답하지 않았습니다.");
      else fail(failure, owner);
    } finally {
      clearTimeout(limit);
      if (reading.current === abort) reading.current = undefined;
    }
  };
  const launch = (action: Extract<RunAction, { kind: "start" | "restart" }>, previousId?: string) =>
    perform(action, async (previous) => {
      const { owner, id } = action;
      const submit = () =>
        action.kind === "start"
          ? start.mutateAsync({ ...ownedBy(owner), id, worktree: null })
          : restart.mutateAsync({ runId: action.runId });
      // A historical refusal must not turn a lookup into a new run through the approval retry.
      const result = previous ? await submit() : await withTrust(owner, submit);
      if (!result) return;
      if (previous) previousSuccess(id, action.kind === "start" ? "시작" : "재시작");
      else onRun(result, previousId);
      await refresh(owner, result.id);
    });
  const stopRun = (run: Run, undoable: boolean) =>
    perform({ kind: "stop", runId: run.id }, async (previous) => {
      const result = await stop.mutateAsync({ runId: run.id });
      if (previous) previousSuccess(run.defId, "중지");
      else
        useToasts.getState().push({
          tone: "info",
          title: `${run.defId} 중지됨`,
          ...(undoable && run.kind === "service" && liveRun(run)
            ? { undo: () => requestRunStopUndo({ run: result, client, generation }) }
            : {}),
        });
      await refresh(ownerOf(run), result.id);
    });
  const deleteDefinition = ({ owner, definition }: Picked) =>
    perform({ kind: "remove", owner, id: definition.def.id, expected: definition }, async (previous) => {
      try {
        await undefine.mutateAsync({ ...ownedBy(owner), id: definition.def.id, expected: definition });
      } catch (error) {
        if (
          error instanceof RpcError &&
          (error.code === "runtime.definition_changed" || error.code === "projects.trust_preview_stale")
        ) {
          await refresh(owner);
        }
        throw error;
      }
      await refresh(owner);
      if (previous) previousSuccess(definition.def.id, "정의 삭제");
      else useToasts.getState().push({ tone: "info", title: `${definition.def.id} 정의 삭제됨` });
    });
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
  const containerAction = (row: Pick<ContainerInfo, "id" | "name">, params: ContainerActionParams, undoing = false) => {
    const { id: shownId, name } = row;
    const daemonId = client.daemonId;
    void perform({ kind: "container", shownId, params }, async (previous) => {
      const result = await act(previous?.kind === "container" ? previous.params : params);
      const label = params.action === "stop" ? "중지" : params.action === "start" ? "시작" : "재시작";
      if (previous) return previousSuccess(name, label);
      if (undoing) return;
      const undo = result.undo;
      const undoStop = (startParams: ContainerActionParams) => {
        if (client.state !== "ready" || client.daemonId !== daemonId) {
          useToasts.getState().push({
            tone: "warn",
            title: "연결이 바뀌어 중지를 되돌리지 않았습니다. 컨테이너 상태를 다시 확인하세요.",
          });
          return;
        }
        containerAction({ id: shownId, name }, startParams, true);
      };
      useToasts.getState().push({
        tone: "info",
        title: `${name} ${label}됨`,
        ...(undo && params.action === "stop" ? { undo: () => undoStop(undo) } : {}),
      });
    });
  };
  const moved = failed?.moved;
  return {
    start: (owner, id, previousId) => void launch({ kind: "start", owner, id }, previousId),
    stop: (run, undoable = true) => {
      if (run.kind !== "service") setConfirm(run);
      else void stopRun(run, undoable);
    },
    restart: (run) => void launch({ kind: "restart", owner: ownerOf(run), id: run.defId, runId: run.id }, run.id),
    edit: (owner, id) => void pick(owner, id, setEditing),
    review: setReviewing,
    remove: (owner, id, run) => {
      if (run?.kind === "service" && liveRun(run)) {
        setNotice("실행 중인 서비스는 먼저 중지한 뒤 삭제해 주세요.");
        return;
      }
      void pick(owner, id, setDeleting);
    },
    containerAction: (action, row) => containerAction(row, { id: row.id, action, expect: { state: row.state } }),
    busy: busy || trust.pending,
    feedback: (
      <>
        {failed?.action && (
          <RunActionRecovery
            action={failed.action}
            error={failed.error}
            onNew={() => {
              if (!requests.release(failed)) return;
              setNotice("새 요청으로 전환했습니다. 목록에서 원하는 동작을 다시 선택해 주세요.");
            }}
          />
        )}
        {failed && !failed.action && (
          <Banner
            tone="danger"
            actions={
              moved && (
                <Button size="sm" onClick={() => void pick(moved.owner, moved.id, setEditing)}>
                  수정
                </Button>
              )
            }
          >
            {messageText(failed.error.code, failed.error.detail, failed.error.diagnosticId)}
            {stateNow(failed.error)}
            <FailureLog error={failed.error} />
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
            key={`${ownerKey(editing.owner)}/${editing.definition.def.id}`}
            owner={editing.owner}
            projectLabel={editing.owner.kind === "project" ? editing.label : undefined}
            definition={editing.definition}
            onClose={() => setEditing(undefined)}
            onSaved={reload}
          />
        )}
        {reviewing !== undefined && (
          <ScheduleReview key={reviewing} id={reviewing} onClose={() => setReviewing(undefined)} />
        )}
        {deleting && (
          <DeleteDialog
            picked={deleting}
            onClose={() => setDeleting(undefined)}
            onDelete={() => {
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
