import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import type { RpcClient } from "../../../rpc/client";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { mainWindow } from "../../../shell/mainWindow";
import { openMain } from "../../../shell/openMain";
import { Button } from "../../../ui";
import { openTarget } from "../../../workbench/open";
import { completeAnswer } from "../chat/chatText";
import { shown } from "../chat/unseen";
import { collect } from "../context/shelf";
import { capture } from "../context/sources";
import { elapsed, stateLabel } from "../model";
import { useAgentsUi } from "../ui";
import s from "./Compare.module.css";
import { comparisonWarnings, type Report, type ResultRow, totals, unavailable, usageText } from "./model";
import { TracePanel } from "./TracePanel";

async function answer(client: RpcClient, { summary, task }: ResultRow, signal: AbortSignal) {
  if (!summary) throw new Error("답변 없음");
  const { id } = task;
  const result = await client.call("agents.timeline", { id, limit: 1, before: summary.position + 1 }, { signal });
  const item = result.items[0];
  if (
    !item ||
    item.position !== summary.position ||
    item.open ||
    item.continuation ||
    item.body.kind !== "answer" ||
    (item.atMs != null && summary.atMs != null && item.atMs !== summary.atMs)
  )
    throw new Error("답변이 바뀌었거나 일부만 읽었습니다.");
  // Outline masks before clipping. Never clip the raw secret before asking for a mask.
  const check = await client.call("secrets.mask", { text: item.body.text }, { signal });
  const label = Array.from(check.text.trimStart())
    .slice(0, 96)
    .join("")
    .replace(/\p{Cc}/gu, " ");
  if (shown(label) !== summary.label) throw new Error("다른 답변입니다.");
  const excerpt = completeAnswer(item.body);
  const source = await capture(client, {
    kind: "answer",
    target: id,
    task: id,
    projectId: task.projectId ?? undefined,
    start: 1,
    end: excerpt.split("\n").length,
    position: item.position,
    turn: item.turn ?? undefined,
    excerpt,
  });
  signal.throwIfAborted();
  return source;
}

function actions(
  row: ResultRow,
  close: () => void,
  transfer: (row: ResultRow) => void,
  trace: (row: ResultRow) => void,
  pending: boolean,
) {
  const { edits, task } = row;
  return (
    <div className={s.line}>
      <Button
        size="sm"
        onClick={() => {
          if (!mainWindow()) {
            openMain({ agent: task.id, view: "changes" });
            close();
          } else if (openTarget({ kind: "agent", id: task.id })) {
            useAgentsUi.getState().setDetailTab(task.id, "changes");
            close();
          }
        }}
      >
        변경 검토
      </Button>
      {row.summary && (
        <Button
          size="sm"
          disabled={pending}
          aria-label={shown(task.title) + " 답변 인계"}
          onClick={() => transfer(row)}
        >
          답변 인계
        </Button>
      )}
      {edits.baseOid && edits.expect && !edits.reason && edits.files.length > 0 && (
        <Button size="sm" aria-label={shown(task.title) + " 기여 기록"} onClick={() => trace(row)}>
          기여 기록
        </Button>
      )}
    </div>
  );
}
function checks({ checks }: ResultRow, close: () => void) {
  if (!checks) return "확인 불가";
  if (!checks.entries.length) return checks.limited ? "확인 불가" : "검사 기록 없음";
  const open = (id: string) => {
    if (!mainWindow()) {
      openMain({ run: id });
      return;
    }
    if (openTarget({ kind: "run", id })) close();
  };
  return (
    <div className={s.stack}>
      {checks.entries.map((item) => (
        <div key={item.runId}>
          <Button size="sm" onClick={() => open(item.runId)}>
            {shown(item.definition)}
          </Button>
          <div>{item.label}</div>
        </div>
      ))}
      {checks.failures.length > 0 ? (
        <details className={s.problem}>
          <summary>미해결 실패 {checks.failures.length}건</summary>
          {checks.failures.map((item) => (
            <Button key={item.runId} size="sm" onClick={() => open(item.runId)}>
              {shown(item.definition)} · {shown(item.runId)}
            </Button>
          ))}
        </details>
      ) : (
        <small>{checks.limited ? "읽은 범위에서 실패 없음" : "미해결 실패 없음"}</small>
      )}
      {checks.limited && <small>일부만 확인함</small>}
    </div>
  );
}
function changes({ edits }: ResultRow) {
  if (edits.reason) return unavailable[edits.reason];
  const n = totals(edits);
  return (
    <>
      <p>
        {n.files}개 · +{n.additions} / −{n.deletions}
        {n.partial && " (확인된 줄만)"}
      </p>
      {n.files > 0 && (
        <details>
          <summary>변경 파일</summary>
          {edits.files.map((f) => (
            <p key={f.path}>{shown(f.path)}</p>
          ))}
        </details>
      )}
    </>
  );
}
function criteria({ criteria, edits }: ResultRow) {
  if (!criteria) return "확인 불가";
  if (!criteria.items.length) return "설정 안 함";
  return (
    <details>
      <summary>
        {edits.archived && "작업 종료 당시 · "}
        {criteria.items.filter((c) => c.status === "passed").length} / {criteria.items.length} 충족
      </summary>
      {criteria.items.map((c, i) => (
        <p key={JSON.stringify([c.label, i])}>
          {c.status === "passed"
            ? "충족"
            : c.status === "failed"
              ? "미충족"
              : c.status === "changedAfter" || c.status === "changedDuring"
                ? "근거 만료"
                : "확인 필요"}{" "}
          · {shown(c.label)}
        </p>
      ))}
    </details>
  );
}
export function Results({ report, close }: { report: Report; close(): void }) {
  const { client } = useRpcSession();
  const { rows, atMs } = report;
  const [trace, pick] = useState<ResultRow>();
  const [pending, busy] = useState(false);
  const [warning, warn] = useState(false);
  const current = useRef<AbortController | undefined>(undefined);
  useLayoutEffect(() => () => current.current?.abort(), []);
  async function transfer(row: ResultRow) {
    if (current.current || client.state !== "ready") return;
    const job = new AbortController();
    current.current = job;
    busy(true);
    warn(false);
    const ok = await collect(client, () => answer(client, row, job.signal), true);
    if (job.signal.aborted) return;
    current.current = undefined;
    busy(false);
    if (ok) close();
    else warn(true);
  }
  const fields: [string, (row: ResultRow) => ReactNode][] = [
    [
      "도구",
      ({ task, identity }) => (
        <>
          {shown(task.profile)} · {stateLabel(task.state)}
          {identity.model && <div>{shown(identity.model)}</div>}
        </>
      ),
    ],
    ["최근 답변", (r) => r.summary?.label ?? "읽은 범위에서 확인 불가"],
    ["경과", ({ task }) => elapsed(Math.max(0, Math.floor(((task.closedMs ?? atMs) - task.createdMs) / 1000)))],
    [
      "기준 커밋",
      ({ edits }) => (
        <>
          <code>{edits.baseOid?.slice(0, 12) ?? "확인 불가"}</code>
          {edits.archived && <p>저장된 검토 기록</p>}
        </>
      ),
    ],
    ["변경", changes],
    ["검사", (r) => checks(r, close)],
    ["완료 조건", criteria],
    ["토큰", (r) => usageText(r.usage).tokens],
    ["도구 보고 비용", (r) => usageText(r.usage).cost],
    ["다음 작업", (r) => actions(r, close, transfer, pick, pending)],
  ];
  return (
    <div className={s.group}>
      <div className={s.line}>
        <h3 className={s.heading}>작업별 결과</h3>
        <small>{new Date(atMs).toLocaleString("ko")}에 조회</small>
      </div>
      {comparisonWarnings(rows).map((message) => (
        <p key={message} className={s.warning}>
          {message}
        </p>
      ))}
      <div className={s.scroll}>
        <table className={s.matrix}>
          <thead>
            <tr>
              <th scope="col">항목</th>
              {rows.map(({ task }) => (
                <th key={task.id} scope="col">
                  {shown(task.title)}
                  <div>
                    <small>{shown(task.id)}</small>
                  </div>
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {fields.map(([label, cell]) => (
              <tr key={label}>
                <th scope="row">{label}</th>
                {rows.map((row) => (
                  <td key={row.task.id}>{cell(row)}</td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <small>
        최근 답변의 첫 부분과 작업별 최근 실행 20건에서 찾은 검사입니다. 최대 세 검사 정의의 근거를 새로 확인합니다.
        비용은 도구의 사용 기록에 금액이 있을 때만 표시합니다.
      </small>
      {warning && <p role="alert">답변을 전부 읽거나 다시 확인하지 못했습니다. 대화에서 필요한 범위를 선택하세요.</p>}
      {trace && <TracePanel item={trace.edits} identity={trace.identity} close={() => pick(undefined)} />}
    </div>
  );
}
