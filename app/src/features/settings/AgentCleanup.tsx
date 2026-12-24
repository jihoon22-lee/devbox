import { CancelledError } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { WORKTREE_DELETE_WARNING } from "../../rpc/agentMessages";
import { cleanupMessage } from "../../rpc/cleanupMessages";
import { RpcError } from "../../rpc/client";
import type { CleanupOptions, Methods } from "../../rpc/gen/rpc";
import { messageFor } from "../../rpc/messages";
import { confirmPolicy, useRpcMutation, useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { exactQuery, isInvalidationPending } from "../../rpc/revisions";
import { Button, ConfirmDialog } from "../../ui";
import { useCurrentProject } from "../projects/store";
import { isProjectTrustError, useProjectTrust } from "../projects/useProjectTrust";
import { CleanupLists, OFF_BASE } from "./CleanupLists";
import { QueryResult } from "./QueryResult";

type Params = Methods["agents.cleanup"]["params"];
const RECHECK = "정리 후보를 다시 확인해 주세요.";
export function AgentCleanup({ projectId }: { projectId: string }) {
  const { client, qc } = useRpcSession();
  const key = ["agents.cleanup_candidates", { projectId }] as const;
  // A shell that leaves a folder sends no event, so a kept answer would still call it used.
  const candidates = useRpcQuery(...key, { staleTime: 0 });
  useTopicInvalidation("agents.changed", [key]);
  const cleanup = useRpcMutation("agents.cleanup");
  const trust = useProjectTrust(projectId);
  const [selected, setSelected] = useState<Params>({ projectId, worktrees: [], branches: [] });
  const [checked, setChecked] = useState<{
    targets: Params;
    data: CleanupOptions;
    welcomeCount: number;
    errorUpdateCount: number;
  }>();
  const snapshot = checked?.targets;
  const [notice, setNotice] = useState("");
  const [preparing, setPreparing] = useState(false);
  const [needsRecheck, setNeedsRecheck] = useState(false);
  const busy = useRef(false),
    mounted = useRef(true),
    version = useRef(0);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      version.current++;
    };
  }, []);
  const current = () => mounted.current && useCurrentProject.getState().id === projectId;
  const readyList = () => {
    if (client.state !== "ready" || isInvalidationPending(qc, key)) return;
    const state = exactQuery<CleanupOptions>(qc, key)?.state;
    if (state?.status === "success" && state.fetchStatus === "idle" && !state.isInvalidated) return state;
  };
  // Check synchronously on click because React may not have rendered a pending refresh yet.
  const stillChecked = () => {
    const latest = readyList();
    return (
      checked &&
      checked.targets.projectId === projectId &&
      checked.welcomeCount === client.welcomeCount &&
      // Query structural sharing preserves this reference when the list and warnings are unchanged.
      latest?.data === checked.data &&
      latest.errorUpdateCount === checked.errorUpdateCount
    );
  };
  const selection = () => ({
    projectId,
    worktrees: selected.worktrees.filter((path) => candidates.data?.worktrees.includes(path)),
    branches: selected.branches.filter((branch) => candidates.data?.branches.includes(branch)),
  });
  const prepare = async (targets: Params) => {
    if (busy.current || !current() || targets.projectId !== projectId || client.state !== "ready") return;
    busy.current = true;
    setPreparing(true);
    setChecked(undefined);
    const stamp = ++version.current;
    const welcomeCount = client.welcomeCount;
    try {
      if (
        targets.worktrees.length &&
        !(await trust.ensure({
          id: projectId,
          operation: "cleanup",
          agentId: null,
          worktrees: targets.worktrees,
          worktree: null,
        }))
      )
        return;
      if (!current() || stamp !== version.current || welcomeCount !== client.welcomeCount) return;
      // refetch can resolve with reverted data on cancellation. Its query promise rejects
      // instead. Also require exactly one cache update so a competing write cannot stand in.
      const before = qc.getQueryState(key)?.dataUpdateCount ?? 0;
      const refresh = candidates.refetch({ throwOnError: true });
      const request = exactQuery(qc, key)?.promise;
      const [result] = await Promise.all([refresh, request]);
      if (!current() || stamp !== version.current) return;
      const fresh = readyList();
      if (
        !request ||
        !fresh?.data ||
        fresh.dataUpdateCount !== before + 1 ||
        fresh.data !== result.data ||
        welcomeCount !== client.welcomeCount
      ) {
        setNotice(RECHECK);
        return;
      }
      const data = fresh.data;
      if (
        targets.worktrees.some((path) => !data.worktrees.includes(path)) ||
        targets.branches.some((branch) => !data.branches.includes(branch))
      ) {
        setNeedsRecheck(false);
        setNotice("정리 후보가 바뀌었습니다. 현재 목록에서 삭제할 항목을 다시 선택하세요.");
        return;
      }
      // Rechecking the same selection after a lost reply must keep its retry ID until cancel.
      setNeedsRecheck(false);
      setNotice("");
      setChecked({
        targets: { ...targets, worktrees: [...targets.worktrees], branches: [...targets.branches] },
        data,
        welcomeCount,
        errorUpdateCount: fresh.errorUpdateCount,
      });
    } catch (error) {
      if (!current() || stamp !== version.current) return;
      if (error instanceof CancelledError) {
        setNotice(RECHECK);
        return;
      }
      const failure = error instanceof RpcError ? error : new RpcError("internal");
      const message = messageFor(failure.code, failure.detail);
      setNotice(`${message.title} ${message.action ?? ""}`);
    } finally {
      busy.current = false;
      if (current()) setPreparing(false);
    }
  };
  const open = () => {
    if (busy.current || !current() || snapshot || !readyList()) return;
    if (confirmPolicy("agents.cleanup") !== "always") throw new Error("Cleanup requires confirmation");
    const targets = selection();
    if (!targets.worktrees.length && !targets.branches.length) return;
    void prepare(targets);
  };
  const confirm = async () => {
    if (busy.current || !current() || !snapshot || needsRecheck || !stillChecked()) return;
    busy.current = true;
    try {
      await cleanup.mutateAsync(snapshot);
      if (!current()) return;
      setChecked(undefined);
      setSelected({ projectId, worktrees: [], branches: [] });
      setNotice("선택 항목을 정리했습니다");
      void candidates.refetch();
    } catch (error) {
      if (!current()) return;
      const failure = error instanceof RpcError ? error : new RpcError("internal");
      const message = cleanupMessage(failure.code, failure.detail, "list");
      setNotice(
        `${message.title} ${message.action ?? ""}${failure.diagnosticId ? ` · 진단 ${failure.diagnosticId}` : ""}`,
      );
      if (isProjectTrustError(failure)) setNeedsRecheck(true);
    } finally {
      busy.current = false;
    }
  };
  const cancel = () => {
    if (cleanup.isPending) return;
    version.current++;
    trust.cancel();
    cleanup.reset();
    setChecked(undefined);
    setNeedsRecheck(false);
    setNotice("");
  };
  const toggle = (kind: "worktrees" | "branches", value: string, checked: boolean) => {
    if (busy.current || snapshot) return;
    setSelected((previous) => ({
      ...previous,
      [kind]: checked ? [...new Set([...previous[kind], value])] : previous[kind].filter((item) => item !== value),
    }));
  };
  const refreshing = candidates.isFetching || client.state !== "ready";
  const stale = !!snapshot && !refreshing && !stillChecked();
  const available = selection();
  const summary = `현재 프로젝트의 작업 폴더 ${snapshot?.worktrees.length ?? 0}개와 브랜치 ${snapshot?.branches.length ?? 0}개를 삭제합니다.`;
  return (
    <section aria-label="정리 후보">
      <h3>현재 프로젝트의 정리 후보</h3>
      <p>닫힌 작업의 폴더와 브랜치 중 삭제할 항목을 선택하세요.</p>
      {/* A second read would cancel the one a press is waiting for. */}
      <Button disabled={cleanup.isPending || preparing} onClick={() => void candidates.refetch()}>
        정리 목록 새로고침
      </Button>
      <QueryResult pending={candidates.isPending} error={candidates.error} retry={() => void candidates.refetch()}>
        {candidates.data && (
          <CleanupLists
            data={candidates.data}
            selected={available}
            disabled={cleanup.isPending || preparing || !!snapshot}
            onToggle={toggle}
          />
        )}
      </QueryResult>
      <Button
        variant="danger"
        disabled={
          cleanup.isPending ||
          preparing ||
          refreshing ||
          candidates.isPending ||
          !!candidates.error ||
          (!available.worktrees.length && !available.branches.length)
        }
        onClick={open}
      >
        선택 항목 정리
      </Button>
      {preparing && <p role="status">정리할 항목을 다시 확인하는 중…</p>}
      {!snapshot && notice && <p role="status">{notice}</p>}
      {trust.notice && <p role="alert">{trust.notice}</p>}
      <ConfirmDialog
        open={!!snapshot}
        title="선택 항목 정리"
        body={snapshot?.worktrees.length ? `${summary} ${WORKTREE_DELETE_WARNING}` : summary}
        confirmLabel="정리"
        disabled={cleanup.isPending || refreshing || stale || needsRecheck}
        onConfirm={() => void confirm()}
        onCancel={cancel}
      >
        <ul>
          {[...(snapshot?.worktrees ?? []), ...(snapshot?.branches ?? [])].map((value) => (
            <li key={value}>
              {value}
              {checked?.data.offBase?.includes(value) && <small> {OFF_BASE}</small>}
            </li>
          ))}
        </ul>
        {notice && <p role="alert">{notice}</p>}
        {stale && !cleanup.isPending && <p role="alert">{RECHECK}</p>}
        {(needsRecheck || stale) && !cleanup.isPending && (
          <Button disabled={refreshing} onClick={() => snapshot && void prepare(snapshot)}>
            다시 확인
          </Button>
        )}
      </ConfirmDialog>
      {trust.dialog}
    </section>
  );
}
