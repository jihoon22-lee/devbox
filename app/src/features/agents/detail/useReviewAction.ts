import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { submoduleDiscardMessage, submoduleUnknownDiscardMessage, teardownFailed } from "../../../rpc/agentMessages";
import { RpcError } from "../../../rpc/client";
import type { MergeKind, Methods } from "../../../rpc/gen/rpc";
import { messageFor } from "../../../rpc/messages";
import { confirmPolicy, useRpcMutation, useRpcQuery } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { useToasts } from "../../../ui";
import { isProjectTrustError, useProjectTrust } from "../../projects/useProjectTrust";
import { closingNote } from "../chat/closingNote";
import { useAskFirst } from "../chat/useAskFirst";
import { type AgentTask, ownerProject } from "../model";
import { useAgentResult } from "./data";
import { openAgentPr } from "./links";
import { freshReviewPatch, reviewSnapshot } from "./reviewPatch";

type Changes = NonNullable<Methods["agents.changes"]["result"]>;
type Check = Methods["agents.discard_check"]["result"];
type Intent =
  | { kind: "merge"; strategy: MergeKind; message: string | null }
  | { kind: "pr"; title: string; body: string }
  | { kind: "discard" };
type Snapshot = { intent: Intent; changes?: Changes; check?: Check };
/**
 * A merge and a PR stop the agent tool before their Git step and, once it succeeds, close the
 * task; with automatic cleanup on, its work folder and local branch go too. The app does not
 * know that setting, so the sentence names the condition. Both confirmations end with it.
 */
const closesTask = (task: AgentTask, body: string) =>
  `${body}\n확인하면 먼저 에이전트 도구를 멈춥니다. 성공하면 작업을 닫고, 자동 정리가 켜져 있으면 로컬 브랜치와 작업 폴더(Git이 무시하는 파일 포함)를 지웁니다. 필요한 파일은 미리 폴더 밖에 보관하세요. 닫힌 작업에는 이어서 지시할 수 없습니다.${closingNote(task)}`;
const mergeMethod: Record<MergeKind, string> = {
  merge: "커밋 기록 유지",
  squash: "커밋 하나로 합치기",
  rebase: "기준 위로 커밋 옮기기",
};
export function useReviewAction(
  task: AgentTask,
  onConflict: (files: string[]) => void,
  /** A missing base or work folder leaves only the session to end. */
  onEndSession: (missingGit: boolean) => void,
) {
  const trust = useProjectTrust(`${task.id}:${task.projectId}:${task.state}`);
  const ask = useAskFirst();
  const changes = useRpcQuery("agents.changes", { id: task.id }, { enabled: false });
  const discardCheck = useRpcQuery("agents.discard_check", { id: task.id }, { enabled: false });
  const merge = useRpcMutation("agents.merge"),
    pr = useRpcMutation("agents.pr"),
    discard = useRpcMutation("agents.discard");
  const apply = useAgentResult(),
    qc = useQueryClient();
  const { generation } = useRpcSession();
  const [snapshot, setSnapshot] = useState<Snapshot>();
  const [notice, setNotice] = useState("");
  const [loading, setLoading] = useState(false);
  const guard = useRef(false),
    version = useRef(0),
    mismatch = useRef(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: A different task must cancel the previous confirmation snapshot.
  useEffect(() => {
    version.current++;
    mismatch.current = false;
    setSnapshot(undefined);
    setNotice("");
    setLoading(false);
    return () => {
      version.current++;
    };
  }, [task.id, task.projectId, task.state === "closed", generation]);
  const errorText = (error: RpcError, kind?: Intent["kind"]) => {
    // A discard's teardown failed while the task is still open, so it is not in the cleanup list:
    // once the command is fixed, the discard is what to try again.
    const message =
      kind === "discard" && error.code === "agents.teardown_failed"
        ? teardownFailed(error.detail, "discard")
        : messageFor(error.code, error.detail);
    return `${message.title} ${message.action ?? ""}${error.diagnosticId ? ` · 진단 ${error.diagnosticId}` : ""}`;
  };
  const offerSessionEnd = (intent: Intent, error: RpcError | null) => {
    if (intent.kind !== "discard") return false;
    const missingGit = error?.code === "agents.no_base_branch";
    if (!missingGit && !(task.worktreePath && error?.code === "agents.worktree_gone")) return false;
    setSnapshot(undefined);
    setNotice("");
    onEndSession(missingGit);
    return true;
  };
  const refresh = async (intent: Intent, stamp: number) => {
    // Only a task with a project's rights offers these actions.
    const owner = ownerProject(task);
    if (!owner) return false;
    setLoading(true);
    const approved = async () => {
      const ok = await trust.ensure({
        id: owner,
        operation: intent.kind,
        agentId: task.id,
        worktrees: [],
        worktree: null,
      });
      if (stamp !== version.current) return false;
      if (!ok) {
        setLoading(false);
        if (snapshot) setNotice("프로젝트 명령 실행 승인을 완료한 뒤 다시 확인하세요.");
        else setSnapshot(undefined);
      }
      return ok;
    };
    // No project command is needed to check whether a task can only be closed
    // without deleting its files. Wait for that read before asking about teardown.
    if (intent.kind !== "discard" && !(await approved())) return false;
    setSnapshot({ intent });
    const keys = [
      ["agents.changes", { id: task.id }],
      ["agents.commits", { id: task.id }],
      ["agents.patch", { id: task.id }],
    ];
    const details: Promise<void>[] = [];
    if (mismatch.current) {
      // External Git changes can be refused before any agents.changed event.
      // Mark all this task's review data stale, including inactive cached files.
      await Promise.all(keys.map((queryKey) => qc.invalidateQueries({ queryKey, refetchType: "none" })));
      for (const queryKey of keys) {
        // The merge/PR snapshot refetch below already refreshes agents.changes.
        if (queryKey[0] === "agents.changes" && intent.kind !== "discard") continue;
        if (queryKey[0] === "agents.patch") continue;
        details.push(qc.refetchQueries({ queryKey, type: "active" }, { throwOnError: true }));
      }
    }
    const [response, reviewed] = await Promise.all([
      intent.kind === "discard" ? discardCheck.refetch() : changes.refetch(),
      Promise.allSettled(details),
    ]);
    if (mismatch.current && !response.error && !reviewed.some((result) => result.status === "rejected")) {
      const token = reviewSnapshot(qc, task.id, generation);
      const patches = qc.getQueryCache().findAll({ queryKey: ["agents.patch", { id: task.id }], type: "active" });
      reviewed.push(
        ...(await Promise.allSettled(
          patches.map((query) => {
            const params = query.queryKey[1] as { path: string };
            return freshReviewPatch(qc, task.id, params.path, token).then(() => {});
          }),
        )),
      );
    }
    if (stamp !== version.current) return;
    if (offerSessionEnd(intent, response.error)) {
      setLoading(false);
      return false;
    }
    const failed = reviewed.find((result) => result.status === "rejected");
    if (response.error || !response.data || failed) {
      setLoading(false);
      const error =
        response.error ??
        (failed?.status === "rejected" && failed.reason instanceof RpcError ? failed.reason : undefined);
      setNotice(
        `${mismatch.current ? "확인한 뒤 작업이 바뀌었습니다. 최신 검토 내용을 확인하지 못했습니다. " : ""}${error ? errorText(error) : "상태를 확인하지 못했습니다. 다시 확인하세요."}`,
      );
      return false;
    }
    if (intent.kind === "discard" && !(await approved())) return false;
    setLoading(false);
    // Only enable the new frozen snapshot once every visible review query succeeds.
    setSnapshot(
      intent.kind === "discard"
        ? { intent, check: { ...(response.data as Check) } }
        : { intent, changes: { ...(response.data as Changes) } },
    );
    return true;
  };
  const open = async (intent: Intent) => {
    if (guard.current || loading || task.state === "closed") return;
    const method = intent.kind === "merge" ? "agents.merge" : intent.kind === "pr" ? "agents.pr" : "agents.discard";
    if (confirmPolicy(method) !== "always") throw new Error("Review action requires confirmation");
    mismatch.current = false;
    setNotice("");
    setLoading(true);
    await refresh(intent, version.current);
  };
  const submoduleState = snapshot?.check?.submodules ?? (snapshot?.check?.hasSubmodules ? "present" : "none");
  const blocked = loading || !snapshot || (!snapshot.check && !snapshot.changes) || submoduleState !== "none";
  const confirm = async () => {
    if (guard.current || blocked || !snapshot) return;
    guard.current = true;
    const stamp = version.current;
    const { intent, changes, check } = snapshot;
    try {
      const verb =
        intent.kind === "merge"
          ? "병합"
          : intent.kind === "pr"
            ? "PR 만들기"
            : task.worktreePath
              ? "폐기"
              : "세션 끝내기";
      const result = await ask.run(verb, (answers) =>
        intent.kind === "discard"
          ? discard.mutateAsync({
              id: task.id,
              expect: {
                headOid: check!.headOid,
                unmergedCommits: check!.unmergedCommits,
                discardFingerprint: check!.fingerprint ?? undefined,
              },
              ...answers,
            })
          : intent.kind === "merge"
            ? merge.mutateAsync({
                id: task.id,
                strategy: intent.strategy,
                message: intent.message,
                expect: { headOid: changes!.headOid, baseOid: changes!.baseOid },
                ...answers,
              })
            : pr.mutateAsync({
                id: task.id,
                title: intent.title,
                body: intent.body,
                expect: { headOid: changes!.headOid, baseOid: changes!.baseOid },
                ...answers,
              }),
      );
      // Cancelled: the confirmation stays as it is.
      if (!result) return;
      apply(result);
      if (intent.kind === "pr" && result.prUrl) {
        const url = result.prUrl;
        useToasts.getState().push({
          tone: "ok",
          title: "PR을 만들었습니다",
          body: url,
          action: { label: "PR 열기", run: () => openAgentPr(url) },
        });
      }
      if (stamp !== version.current) return;
      setSnapshot(undefined);
      setNotice("");
    } catch (error) {
      if (stamp !== version.current) return;
      const failure = error instanceof RpcError ? error : new RpcError("internal");
      if (offerSessionEnd(intent, failure)) return;
      setNotice(errorText(failure, intent.kind));
      if (
        intent.kind === "discard" &&
        (failure.code === "agents.not_repo" || failure.code === "agents.unsafe_worktree" || failure.code === "internal")
      ) {
        // Metadata can disappear while the confirmation is open. Discard consent
        // never authorizes closing. Only a fresh read can offer that choice.
        setSnapshot({ intent });
        mismatch.current = true;
        setLoading(true);
        const current = await discardCheck.refetch();
        if (stamp !== version.current) return;
        setLoading(false);
        if (!offerSessionEnd(intent, current.error) && current.error && current.error.code !== failure.code) {
          setNotice(`${errorText(failure, intent.kind)}\n${errorText(current.error)}`);
        }
      } else if (isProjectTrustError(failure) || failure.code === "agents.worktree_changes_hidden") {
        // Changed commands or hidden edits invalidate the review. Let the user resolve the cause
        // before an explicit recheck obtains a fresh snapshot.
        setSnapshot({ intent });
        mismatch.current = true;
        await Promise.all(
          ["agents.changes", "agents.commits", "agents.patch", "agents.discard_check"].map((method) =>
            qc.invalidateQueries({ queryKey: [method, { id: task.id }], refetchType: "none" }),
          ),
        );
      } else if (failure.code === "agents.state_changed") {
        // Remove the old snapshot while refreshing. No mutation is retried here.
        setSnapshot({ intent });
        mismatch.current = true;
        await refresh(intent, stamp);
      } else if (failure.code === "agents.conflict") {
        const detail = failure.detail as { files?: string[] } | undefined;
        onConflict(detail?.files ?? []);
        setSnapshot(undefined);
      }
    } finally {
      guard.current = false;
    }
  };
  const cancel = () => {
    if (guard.current) return;
    version.current++;
    trust.cancel();
    mismatch.current = false;
    setSnapshot(undefined);
    setLoading(false);
    setNotice("");
  };
  const inline = !task.worktreePath;
  const label =
    snapshot?.intent.kind === "discard"
      ? inline
        ? "세션 끝내기"
        : "작업 폴더와 브랜치 삭제"
      : snapshot?.intent.kind === "pr"
        ? "PR 만들기"
        : snapshot?.intent.kind === "merge"
          ? `${snapshot.changes?.base ?? task.baseBranch}에 병합 · ${mergeMethod[snapshot.intent.strategy]}`
          : "병합";
  const body =
    snapshot?.intent.kind === "discard"
      ? inline
        ? `이 에이전트 작업의 세션을 끝냅니다.${closingNote(task)}${snapshot.check ? ` HEAD ${snapshot.check.headOid} · 병합하지 않은 커밋 ${snapshot.check.unmergedCommits}개` : " 현재 상태 확인 중…"}`
        : submoduleState === "present"
          ? `${submoduleDiscardMessage.title} ${submoduleDiscardMessage.action}`
          : submoduleState === "unknown"
            ? `${submoduleUnknownDiscardMessage.title} ${submoduleUnknownDiscardMessage.action}`
            : snapshot.check
              ? `${snapshot.check.unmergedCommits === 0 && snapshot.check.dirtyFiles === 0 ? "작업 폴더와 브랜치를 지웁니다." : `병합하지 않은 커밋 ${snapshot.check.unmergedCommits}개와 커밋하지 않은 파일 ${snapshot.check.dirtyFiles}개가 사라집니다.`}${closingNote(task)} HEAD ${snapshot.check.headOid}`
              : "현재 상태 확인 중…"
      : closesTask(
          task,
          snapshot?.changes
            ? `기준 ${snapshot.changes.base} · 브랜치 ${task.branch} · 앞섬 ${snapshot.changes.ahead} · 뒤처짐 ${snapshot.changes.behind}\nHEAD ${snapshot.changes.headOid} · 기준 ${snapshot.changes.baseOid}${snapshot.intent.kind === "pr" ? `\nPR 제목: ${snapshot.intent.title}\n${snapshot.intent.body}` : snapshot.intent.message ? `\n커밋 메시지: ${snapshot.intent.message}` : ""}`
            : "현재 상태 확인 중…",
        );
  return {
    snapshot: trust.dialog ? undefined : snapshot,
    trustDialog: trust.dialog,
    trustNotice: trust.notice,
    askDialogs: ask.dialogs,
    open,
    confirm,
    cancel,
    label,
    body: `${task.title}\n${body}${notice ? `\n${notice}` : ""}`,
    busy: merge.isPending || pr.isPending || discard.isPending || loading || trust.pending || ask.asking,
    blocked,
    loading,
    notice,
    retry: () => snapshot && refresh(snapshot.intent, version.current),
  };
}
