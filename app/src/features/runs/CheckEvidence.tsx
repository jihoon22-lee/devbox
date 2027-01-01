import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import type { CodeSnapshot, RecheckRun, Run, RunOrigin, VerificationEvidence } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { mainWindow } from "../../shell/mainWindow";
import { openMain } from "../../shell/openMain";
import { Button, ConfirmDialog } from "../../ui";
import { openTarget } from "../../workbench/open";
import { CollectButton } from "../agents/context/ContextButton";
import { runText } from "../agents/context/model";
import { capture } from "../agents/context/sources";
import s from "./CheckEvidence.module.css";
import { FailureLog } from "./FailureLog";
import { checkLabel, liveRun } from "./runPresentation";
import { useRecheck } from "./useRecheck";

const originLabel: Record<RunOrigin, string> = {
  direct: "직접 실행",
  agent: "에이전트 검사",
  schedule: "예약",
  launch: "프로젝트 시작",
  workflow: "워크플로",
  recheck: "재검사",
  unknown: "이전 기록 · 출처 확인 불가",
};

export { checkLabel } from "./runPresentation";

function RunLink({ id, label }: { id: string; label: string }) {
  return (
    <Button size="sm" onClick={() => (mainWindow() ? openTarget({ kind: "run", id }) : openMain({ run: id }))}>
      {label} · {id}
    </Button>
  );
}

function changed(a: CodeSnapshot | null, b: CodeSnapshot | null) {
  if (!a || !b) return "비교할 자료 없음";
  return (
    [
      a.head !== b.head && "HEAD",
      a.index !== b.index && "스테이지",
      a.changes !== b.changes && "작업 파일",
      a.worktree !== b.worktree && "작업 사본",
      a.definition !== b.definition && "검사 정의",
    ]
      .filter(Boolean)
      .join(", ") || "차이 없음"
  );
}

function Details({ proof }: { proof: VerificationEvidence }) {
  return (
    <>
      <div>
        시작 HEAD <code>{proof.before?.head ?? "확인 불가"}</code>
      </div>
      <div>시작 → 종료 · {changed(proof.before, proof.after)}</div>
      <div>종료 → 조회 · {changed(proof.after, proof.current)}</div>
      {proof.validity === "unknown" && (
        <div>시점별 Git 상태나 선행 실행을 확인하지 못했습니다. 비교 가능한 기록과 지원 범위를 확인하세요.</div>
      )}
      {proof.previous && <RunLink id={proof.previous} label="이전 검사" />}
      {proof.rechecks.map((id) => (
        <RunLink key={id} id={id} label="후속 재검사" />
      ))}
      {proof.unresolved.length > 0 && <div>같은 작업 폴더에 해결되지 않은 실패가 있습니다.</div>}
      {proof.unresolved.map((row) => (
        <RunLink key={row.runId} id={row.runId} label={`미해결 · ${row.definition}`} />
      ))}
      {proof.historyLimited && <div>일부 이력만 확인했습니다. 이전 실패가 더 있을 수 있습니다.</div>}
    </>
  );
}

type Props = { run: Run; cwd?: string | null; readOnly?: boolean; onRetry?: (run: Run) => void };
export function CheckEvidence(props: Props) {
  const [open, setOpen] = useState(false);
  const { run } = props;
  return (
    <div>
      <Button size="sm" aria-expanded={open} onClick={() => setOpen(!open)}>
        {run.kind === "service" ? "실행 경로" : "검사 근거와 실행 경로"}
      </Button>
      {open && <Panel {...props} key={`${run.id}:${run.startedMs}:${run.attemptId}:${run.state}`} />}
    </div>
  );
}

function Panel({ run, cwd, readOnly, onRetry }: Props) {
  const { client, state, generation } = useRpcSession();
  const qc = useQueryClient();
  const [review, setReview] = useState<{ token: RecheckRun; session: number; welcome: number; current: string }>();
  const [changedAt, setChangedAt] = useState(0);
  const params = { runId: run.id };
  const opts = { refetchOnMount: "always", refetchOnWindowFocus: "always" } as const;
  const check = run.kind !== "service";
  const evidence = useRpcQuery("runtime.evidence", params, { ...opts, enabled: check });
  const history = useRpcQuery("runtime.lineage", params, opts);
  const retry = useRecheck(run.id);
  useTopicInvalidation("runtime.changed", [["runtime.lineage", params]], (event) => {
    if (event.projectId !== run.projectId) return false;
    setChangedAt(Date.now());
    return true;
  });
  const refresh = () => {
    void history.refetch();
    if (check) void evidence.refetch();
  };
  const observed = evidence.data?.run;
  const matching =
    observed?.id === run.id &&
    observed.startedMs === run.startedMs &&
    observed.attemptId === run.attemptId &&
    observed.state === run.state;
  const proof = check && matching ? evidence.data : undefined;
  const line = history.data?.runId === run.id && history.data.startedMs === run.startedMs ? history.data : undefined;
  const outdated = check && changedAt > evidence.dataUpdatedAt;
  const stale =
    outdated || state !== "ready" || evidence.isFetching || history.isFetching || !!history.error || !!evidence.error;
  const token = proof?.recheck;
  const enabled = !readOnly && !stale && !!line && !!token && token.runId === run.id && !retry.busy && !retry.unknown;
  const current =
    enabled &&
    review?.session === generation &&
    review?.token.expect === token?.expect &&
    review?.welcome === client.welcomeCount &&
    review?.current === JSON.stringify(proof?.current);
  const submit = async (lookup = false) => {
    const selected = lookup ? retry.unknown?.token : current ? review?.token : undefined;
    if (!selected) return;
    setReview(undefined);
    try {
      const next = await retry.submit(selected, lookup);
      if (!next) return;
      void qc.invalidateQueries({ queryKey: ["runtime.runs"] });
      void qc.invalidateQueries({ queryKey: ["runtime.evidence", params] });
      if (onRetry) onRetry(next);
      else openTarget({ kind: "run", id: next.id });
    } catch {
      // No automatic retry. The mutation retains the receipt for an explicit lookup.
    }
  };
  return (
    <section className={s.panel} aria-label="실행 근거">
      <div className={s.row}>
        <strong>{line ? originLabel[line.origin] : "실행 경로 확인 중"}</strong>
        <Button size="sm" disabled={state !== "ready" || history.isFetching || evidence.isFetching} onClick={refresh}>
          근거 새로고침
        </Button>
      </div>
      <div>
        {run.defId} · {cwd ?? run.windows?.directory ?? "폴더 확인 불가"}
      </div>
      {run.agentId && (
        <Button
          size="sm"
          onClick={() => {
            if (run.agentId) {
              if (mainWindow()) openTarget({ kind: "agent", id: run.agentId });
              else openMain({ agent: run.agentId });
            }
          }}
        >
          관련 작업 · {run.agentId}
        </Button>
      )}
      {stale && (
        <div role="status">
          {state !== "ready"
            ? "다시 연결한 뒤 확인하세요."
            : history.error || evidence.error
              ? "근거를 읽지 못했습니다."
              : outdated
                ? "실행 이력이 바뀌었습니다. 근거를 새로고침하세요."
                : "근거를 확인하고 있습니다."}
        </div>
      )}
      {check &&
        !stale &&
        (proof ? (
          <div className={s.row}>
            <strong>{checkLabel(run, proof.validity)}</strong>
            <span>{new Date(evidence.dataUpdatedAt).toLocaleTimeString("ko")} 조회 기준</span>
            {token && !readOnly && (
              <Button
                size="sm"
                disabled={!enabled}
                onClick={() =>
                  setReview({
                    token,
                    session: generation,
                    welcome: client.welcomeCount,
                    current: JSON.stringify(proof?.current),
                  })
                }
              >
                이 실행 재검사
              </Button>
            )}
          </div>
        ) : (
          <div>실행이 바뀌었습니다. 다시 확인하세요.</div>
        ))}
      {retry.busy && <p role="status">재검사 접수 중</p>}
      {retry.unknown && (
        <Button size="sm" disabled={retry.busy || state !== "ready"} onClick={() => void submit(true)}>
          이전 재검사 접수 확인
        </Button>
      )}
      {retry.error && (
        <div role="alert">
          {messageText(retry.error.code, retry.error.detail, retry.error.diagnosticId)}
          <FailureLog error={retry.error} />
        </div>
      )}
      {line?.blocked.map((blocked, index) => (
        <div key={`${blocked.requested}:${blocked.atMs}:${index}`}>
          {blocked.requested} 시작 안 됨 · {originLabel[blocked.origin]} · {new Date(blocked.atMs).toLocaleString("ko")}{" "}
          · 시도 {blocked.attemptId ?? "확인 불가"}
        </div>
      ))}
      {line?.dependencies.map((item) => (
        <div key={item.runId}>
          <RunLink id={item.runId} label={`선행 · ${item.definition}`} />
          <div>
            {item.reused ? "기존 서비스 재사용" : "새로 시작"}
            {item.changedDefinition ? " · 정의 변경" : item.changedDefinition === null ? " · 선행 정의 확인 불가" : ""}{" "}
            · 시도 {item.attemptId ?? "확인 불가"}
          </div>
        </div>
      ))}
      {proof && !stale && (
        <>
          <Details proof={proof} />
          {!liveRun(proof.run) && (
            <CollectButton
              label="검사 결과 담기"
              read={(client) => {
                const text = runText(proof);
                return capture(client, {
                  kind: "run",
                  target: run.id,
                  projectId: run.projectId ?? undefined,
                  task: run.agentId,
                  start: 1,
                  end: text.split("\n").length,
                  excerpt: text,
                });
              }}
            />
          )}
        </>
      )}
      {review && (
        <ConfirmDialog
          open
          title={`${run.defId} 재검사`}
          body={`${cwd ?? run.windows?.directory ?? "기록된 폴더"}에서 기존 정의와 선행 작업을 다시 실행합니다. 원래 실행 ${run.id}은 보존됩니다.`}
          tone="primary"
          confirmLabel="재검사 실행"
          disabled={!current}
          onCancel={() => setReview(undefined)}
          onConfirm={() => void submit()}
        >
          {!current && <p>근거가 바뀌었거나 조회 중입니다. 닫고 다시 확인하세요.</p>}
        </ConfirmDialog>
      )}
    </section>
  );
}
