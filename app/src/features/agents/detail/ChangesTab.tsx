import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { RpcError } from "../../../rpc/client";
import { localizedError } from "../../../rpc/messages";
import { useRpcQuery } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, EmptyState, useToasts } from "../../../ui";
import type { DiffRange } from "../../../ui/diff";
import { useKept, useKeptScroll } from "../../../workbench/kept";
import { type OpenRequest, useOpenRequest } from "../../folders/openRequest";
import { ChangesList } from "../../source/ChangesList";
import { SourceDiff } from "../../source/SourceDiff";
import type { AgentTask } from "../model";
import { QuoteButton } from "../quotes/QuoteDialog";
import s from "./Detail.module.css";
import { QueryError } from "./QueryError";
import { freshReviewPatch } from "./reviewPatch";
import { useReviewSignature, useReviewSnapshot } from "./reviewSignature";
import { useSeen } from "./seen";

function isSafeRelPath(rel: string) {
  return (
    rel.length > 0 &&
    !rel.startsWith("/") &&
    !rel.includes("\0") &&
    !rel.includes("\\") &&
    !rel.split("/").some((part) => part === "" || part === "." || part === "..")
  );
}

export function ChangesTab({
  agentId,
  task,
  closed,
  worktreePath,
  open,
  onQuote,
}: {
  agentId: string;
  task?: AgentTask;
  closed?: boolean;
  worktreePath?: string | null;
  /** A file to show, as seen from the work folder. Each version is handled once. */
  open?: OpenRequest;
  onQuote?: () => void;
}) {
  const changes = useRpcQuery("agents.changes", { id: agentId });
  const [selected, setSelected] = useKept<string | undefined>("changes.file", undefined);
  /** The file that was asked for from elsewhere: another one must not be read as its change. */
  const [asked, setAsked] = useKept<string | undefined>("changes.asked", undefined);
  const opening = useOpenRequest(`changes:${agentId}`, open, ({ path }) => setAsked(path));
  const select = (path: string) => {
    setSelected(path);
    setAsked(undefined);
  };
  const entries = useSeen((state) => state.entries);
  const [verified, setVerified] = useState<Record<string, { signature: string; snapshot: string }>>({});
  const [refreshed, setRefreshed] = useState<{ path: string; snapshot: string; version: number }>();
  const [verificationError, setVerificationError] = useState<{
    path: string;
    snapshot: string;
    version: number;
    error: RpcError;
  }>();
  const [readVersion, setReadVersion] = useState(0);
  const [selection, setSelection] = useState<{ path: string; patch: string; range: DiffRange }>();
  const files = changes.data?.files ?? [];
  // The list has its files as seen from the root of the repository, which may lie above the work folder.
  const prefix = changes.data?.prefix;
  const wanted = asked === undefined ? selected : prefix ? `${prefix}/${asked}` : asked;
  const chosen = files.find((file) => file.path === wanted);
  const absent = opening || (!chosen && asked !== undefined);
  const current = absent ? undefined : (chosen ?? files[0]);
  // The list may be older than the change.
  const looking = !changes.isFetchedAfterMount || changes.isFetching;
  useEffect(() => {
    if (absent && changes.data && !changes.isFetchedAfterMount && !changes.isFetching) void changes.refetch();
  });
  const path = current?.path ?? "";
  const patchScroll = useKeptScroll(`patch:${path}`);
  const patch = useRpcQuery("agents.patch", { id: agentId, path }, { enabled: !!current });
  const snapshot = useReviewSnapshot(agentId);
  const { qc } = useRpcSession();
  useEffect(() => {
    if (!path) return;
    let current = true;
    setVerificationError(undefined);
    // Only the selected patch is queried. A refresh makes off-selection marks
    // unverified until those files are selected again, avoiding query fan-out.
    void freshReviewPatch(qc, agentId, path, snapshot)
      .then(() => {
        if (current) setRefreshed({ path, snapshot, version: readVersion });
      })
      .catch((error) => {
        if (current)
          setVerificationError({
            path,
            snapshot,
            version: readVersion,
            error: error instanceof RpcError ? error : new RpcError("internal"),
          });
      });
    return () => {
      current = false;
    };
  }, [agentId, path, snapshot, qc, readVersion]);
  const retryPatch = async () => {
    setRefreshed(undefined);
    setVerificationError(undefined);
    setReadVersion((version) => version + 1);
  };
  const patchError =
    patch.error ??
    (verificationError?.path === path &&
    verificationError.snapshot === snapshot &&
    verificationError.version === readVersion
      ? verificationError.error
      : null);
  const reviewing = changes.isFetching || patch.isFetching;
  const stale =
    reviewing ||
    !!changes.error ||
    !!patchError ||
    refreshed?.path !== path ||
    refreshed?.snapshot !== snapshot ||
    refreshed?.version !== readVersion;
  const signature = useReviewSignature(changes.data ?? undefined, current, patch.data);
  useEffect(() => {
    if (!signature || stale) return;
    setVerified((previous) =>
      previous[path]?.signature === signature && previous[path]?.snapshot === snapshot
        ? previous
        : { ...previous, [path]: { signature, snapshot } },
    );
  }, [signature, stale, path, snapshot]);
  const seen = (file: (typeof files)[number]) => {
    const trusted =
      file.path === path
        ? !stale
          ? signature
          : undefined
        : !changes.isFetching && !changes.error && verified[file.path]?.snapshot === snapshot
          ? verified[file.path]?.signature
          : undefined;
    return !!trusted && entries[JSON.stringify([agentId, file.path])] === trusted;
  };
  const marked = current && seen(current);
  const nextUnseen = files.find((file) => file.path !== path && !seen(file));
  const range = selection?.path === path && selection.patch === patch.data?.patch ? selection.range : undefined;
  return (
    <>
      <QueryError query={changes} />
      {changes.data && (
        <p className={s.changeSummary}>
          {closed && (
            <>
              종료할 때 확인한 기록 · 검토 HEAD {changes.data.headOid} · 기준 {changes.data.baseOid}
              <br />
            </>
          )}
          기준 {changes.data.base} 대비 · 앞섬 {changes.data.ahead} · 뒤처짐 {changes.data.behind}
        </p>
      )}
      {changes.data === undefined && !changes.error && <p role="status">변경 내용을 불러오는 중…</p>}
      {/* `null`: the task has no base branch, so there is nothing to compare. */}
      {changes.data !== undefined && !files.length && <EmptyState title="변경한 파일이 없습니다" />}
      {/* An old list whose new reading failed cannot tell. */}
      {absent && !!changes.data && (looking || !changes.error) && (
        <p role="status">{looking ? "변경 내용을 불러오는 중…" : "이 파일은 지금 변경 목록에 없습니다."}</p>
      )}
      {!!files.length && (
        <div className={s.changes}>
          <ChangesList
            mode="review"
            files={files}
            selectedPath={path}
            onSelectPath={select}
            isSeen={seen}
            className={s.files}
            itemClassName={s.file}
          />
          <div ref={patchScroll} className={s.patch}>
            <div className={s.patchActions}>
              {current && (
                <Button
                  size="sm"
                  disabled={stale || !signature}
                  onClick={() => {
                    if (!signature) return;
                    if (marked) useSeen.getState().unmark(agentId, path);
                    else {
                      useSeen.getState().mark(agentId, path, signature);
                      if (nextUnseen) select(nextUnseen.path);
                    }
                  }}
                >
                  {marked ? "검토 표시 취소" : nextUnseen ? "검토 완료 · 다음 파일" : "검토 완료"}
                </Button>
              )}
              {!range && !closed && patch.data?.patch && (
                <span className={s.quoteHint}>변경한 줄을 선택하면 지시에 인용할 수 있습니다.</span>
              )}
              {range && !closed && task?.id === agentId && (
                <QuoteButton
                  key={JSON.stringify([path, range.side, range.from, range.to])}
                  task={task}
                  stale={stale}
                  raw={range.text}
                  onQuote={onQuote}
                  source={{
                    kind: "diff",
                    task: agentId,
                    path: range.side === "old" ? (current?.oldPath ?? path) : path,
                    side: range.side,
                    from: range.from,
                    to: range.to,
                    prefix: prefix || undefined,
                  }}
                />
              )}
              {"__TAURI_INTERNALS__" in window &&
                !closed &&
                worktreePath &&
                current &&
                current.status !== "deleted" &&
                isSafeRelPath(current.path) && (
                  <Button
                    size="sm"
                    onClick={() => {
                      const fullPath = `${worktreePath.replace(/\/+$/, "")}/${current.path}`;
                      void invoke("open_file_location", {
                        editor: "vscode",
                        path: fullPath,
                        line: 1,
                        column: 1,
                      }).catch((error) =>
                        useToasts.getState().push({
                          tone: "danger",
                          title: "VS Code로 파일을 열지 못했습니다",
                          body: localizedError(error, "VS Code가 설치되어 있는지 확인해 주세요."),
                        }),
                      );
                    }}
                  >
                    VS Code로 파일 열기
                  </Button>
                )}
            </div>
            <QueryError query={{ error: patchError, refetch: retryPatch }} />
            {stale && patch.data && (
              <p role="status">
                {reviewing
                  ? "최신 변경 내용을 확인하는 중입니다. 표시된 내용은 이전 조회 결과입니다."
                  : "최신 변경 내용을 확인하지 못했습니다. 표시된 내용은 이전 조회 결과입니다."}
              </p>
            )}
            {current && !patch.data && !patch.error && <p role="status">파일 변경 내용을 불러오는 중…</p>}
            {patch.data?.truncated && <p role="status">파일 변경 내용이 너무 길어 일부만 가져왔습니다.</p>}
            {patch.data && (
              <SourceDiff
                mode="review"
                path={path}
                snapshot={patch.data}
                onSelectLines={(range) => setSelection({ path, patch: patch.data!.patch, range })}
              />
            )}
          </div>
        </div>
      )}
    </>
  );
}
