import type { QueryClient } from "@tanstack/react-query";
import { useLayoutEffect, useRef, useState } from "react";
import type { RpcClient } from "../../rpc/client";
import type { CodeSnapshot, RecheckRun, Run, RunLineage, RunOrigin, VerificationEvidence } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { isInvalidationPending } from "../../rpc/revisions";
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
import { attemptKey, useRecheck } from "./useRecheck";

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
      {open && <Panel {...props} key={`${attemptKey(run)}:${run.state}:${!!props.readOnly}`} />}
    </div>
  );
}

// Bind a decision to both reads, including updates with identical data or timestamps.
// Check the live cache again at the click, before React has necessarily rendered a change.
function observations(qc: QueryClient, client: RpcClient, runId: string) {
  const proofKey = ["runtime.evidence", { runId }];
  const historyKey = ["runtime.lineage", { runId }];
  const evidence = qc.getQueryState<VerificationEvidence>(proofKey);
  const history = qc.getQueryState<RunLineage>(historyKey);
  const welcome = client.welcomeCount;
  const idle = () =>
    client.state === "ready" &&
    client.welcomeCount === welcome &&
    !isInvalidationPending(qc, proofKey) &&
    !isInvalidationPending(qc, historyKey) &&
    !qc.isFetching({ queryKey: proofKey }) &&
    !qc.isFetching({ queryKey: historyKey });
  const current = () =>
    idle() &&
    evidence?.status === "success" &&
    history?.status === "success" &&
    !evidence.isInvalidated &&
    !history.isInvalidated &&
    qc.getQueryState(proofKey) === evidence &&
    qc.getQueryState(historyKey) === history;
  return { evidence, history, welcome, idle, current };
}

function Panel({ run, cwd, readOnly, onRetry }: Props) {
  const { client, qc, state } = useRpcSession();
  const [review, setReview] = useState<{ token: RecheckRun; current(): boolean }>();
  const [outdated, setOutdated] = useState(false);
  const changes = useRef(0);
  const mounted = useRef(false);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const params = { runId: run.id };
  const opts = { refetchOnMount: "always", refetchOnWindowFocus: "always" } as const;
  const check = run.kind !== "service";
  const evidence = useRpcQuery("runtime.evidence", params, { ...opts, enabled: check });
  const history = useRpcQuery("runtime.lineage", params, opts);
  const retry = useRecheck(run, readOnly);
  const [fresh, setFresh] = useState<{ receipt: NonNullable<typeof retry.receipt>; current(): boolean }>();
  useTopicInvalidation("runtime.changed", [["runtime.lineage", params]], (event) => {
    if (event.projectId !== run.projectId) return false;
    changes.current++;
    setFresh(undefined);
    setOutdated(check);
    return true;
  });
  const refresh = async () => {
    if (!check) return void history.refetch();
    const before = observations(qc, client, run.id);
    if (!before.idle()) return;
    const change = changes.current;
    const receipt = retry.forReview();
    setFresh(undefined);
    try {
      const options = { throwOnError: true };
      await Promise.all([evidence.refetch(options), history.refetch(options)]);
    } catch {
      // A cancelled or failed half cannot be completed by a later background refresh.
      return;
    }
    const after = observations(qc, client, run.id);
    if (
      change !== changes.current ||
      before.welcome !== after.welcome ||
      !after.current() ||
      after.evidence?.dataUpdateCount !== (before.evidence?.dataUpdateCount ?? 0) + 1 ||
      after.history?.dataUpdateCount !== (before.history?.dataUpdateCount ?? 0) + 1
    )
      return;
    setOutdated(false);
    if (receipt) setFresh({ receipt, current: after.current });
  };
  const observed = evidence.data?.run;
  const matching = observed && attemptKey(observed) === attemptKey(run) && observed.state === run.state;
  const proof = check && matching ? evidence.data : undefined;
  const line = history.data?.runId === run.id && history.data.startedMs === run.startedMs ? history.data : undefined;
  const stale =
    outdated || state !== "ready" || evidence.isFetching || history.isFetching || !!history.error || !!evidence.error;
  const token = proof?.recheck;
  const valid = !readOnly && !stale && !!line && !!token && token.runId === run.id && !retry.busy;
  const enabled = valid && !retry.blocked;
  const current = enabled && review?.token === token && !!review?.current();
  const canSetAside = valid && retry.unavailable && fresh?.receipt === retry.receipt && !!fresh?.current();
  const choose = () => {
    const seen = observations(qc, client, run.id);
    if (enabled && token && seen.current() && seen.evidence?.data === proof && seen.history?.data === line)
      setReview({ token, current: seen.current });
  };
  const submit = async (lookup = false) => {
    const selected = lookup ? retry.receipt?.token : current && review?.current() ? review.token : undefined;
    if (!selected) return;
    const welcome = client.welcomeCount;
    setReview(undefined);
    try {
      const next = await retry.submit(selected, lookup);
      if (!next) return;
      void qc.invalidateQueries({ queryKey: ["runtime.runs"] });
      void qc.invalidateQueries({ queryKey: ["runtime.evidence", params] });
      if (!mounted.current || client.state !== "ready" || client.welcomeCount !== welcome) return;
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
        <Button
          size="sm"
          disabled={state !== "ready" || history.isFetching || evidence.isFetching}
          onClick={() => void refresh()}
        >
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
              <Button size="sm" disabled={!enabled} onClick={choose}>
                이 실행 재검사
              </Button>
            )}
          </div>
        ) : (
          <div>실행이 바뀌었습니다. 다시 확인하세요.</div>
        ))}
      {retry.busy && <p role="status">재검사 접수 중</p>}
      {retry.other && (
        <p role="status">
          같은 실행의 다른 시도에 접수 여부를 모르는 재검사가 있습니다. 후속 재검사 이력을 먼저 확인하세요.
          {!readOnly && " [이 실행 재검사]는 현재 시도에 대한 새 요청입니다."}
        </p>
      )}
      {retry.receipt && !retry.unavailable && (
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
      {retry.receipt && retry.unavailable && (
        <>
          <p>
            이전 재검사의 접수 여부를 더 이상 조회할 수 없습니다. [근거 새로고침]을 눌러 실행 이력과 후속 재검사를
            확인하세요. 이미 접수됐다면 같은 검사가 두 번 실행될 수 있습니다.
          </p>
          <Button
            size="sm"
            disabled={!canSetAside}
            onClick={() => {
              if (!canSetAside || !fresh?.current()) return;
              setReview(undefined);
              setFresh(undefined);
              retry.setAside(fresh.receipt);
            }}
          >
            새 요청으로 전환
          </Button>
          <span>전환만으로 실행되지 않습니다. 필요하면 [이 실행 재검사]를 다시 선택하세요.</span>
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
