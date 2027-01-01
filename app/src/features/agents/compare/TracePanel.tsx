import { useCallback, useEffect, useRef, useState } from "react";
import type { TaskComparison } from "../../../rpc/gen/rpc";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Dialog } from "../../../ui";
import { composing } from "../../../workbench/input";
import { downloadTextResult } from "../../tools/transforms/frame/ToolActions";
import { shown } from "../chat/unseen";
import s from "./Compare.module.css";
import { type Annotation, asTrace, attributed, checkExport, type Trace, type TraceIdentity, traceIndex } from "./trace";

type Props = { item: TaskComparison; identity: TraceIdentity; close(): void };
type Ready = { trace: Trace; text: string; session: number; choice: string };
const rangeName = (start: number, count: number) => (count === 1 ? `${start}줄` : `${start}–${start + count - 1}줄`);

export function TracePanel({ item, identity, close }: Props) {
  const { client, state } = useRpcSession();
  const [compact, pick] = useState(false);
  const [annotations, edit] = useState<ReadonlyMap<string, Annotation>>(new Map());
  const [preview, show] = useState<Ready>();
  const [message, warn] = useState("");
  const [sent, mark] = useState(false);
  const [checking, busy] = useState(false);
  const active = useRef<AbortController | undefined>(undefined);
  const source = JSON.stringify([item, identity]);
  const choice = JSON.stringify([source, compact, ...annotations]);
  const last = useRef(choice);
  last.current = choice;
  const ready =
    state === "ready" && preview?.session === client.welcomeCount && preview.choice === choice ? preview : undefined;
  const update = (key: string, value: string) => {
    const next = new Map(annotations);
    if (value === "human" || value === "mixed" || value === "unknown") next.set(key, value);
    else next.delete(key);
    edit(next);
    show(undefined);
    mark(false);
    warn("");
  };
  const cancel = useCallback(() => {
    active.current?.abort();
    active.current = undefined;
  }, []);
  useEffect(() => cancel, [cancel]);
  useEffect(() => {
    if (state === "ready") return;
    cancel();
    busy(false);
    show(undefined);
  }, [state, cancel]);
  const verify = async (save: boolean) => {
    if (client.state !== "ready" || active.current || composing() || (save && !ready)) return;
    const job = new AbortController();
    const session = client.welcomeCount;
    active.current = job;
    warn("");
    busy(true);
    mark(false);
    try {
      const trace =
        save && ready
          ? ready.trace
          : asTrace(item, identity, { when: new Date(), stamp: crypto.randomUUID(), annotations, compact });
      const text = await checkExport(client, item, trace, job.signal);
      if (last.current !== choice || session !== client.welcomeCount || client.state !== "ready" || job.signal.aborted)
        return;
      if (save && ready) {
        if (text !== ready.text) throw new Error("changed");
        downloadTextResult(text, `agent-trace-${trace.id}.json`);
        mark(true);
        show(undefined);
      } else show({ text, trace, session, choice });
    } catch {
      if (!job.signal.aborted) {
        show(undefined);
        warn("기록을 확인하거나 저장하지 못했습니다. 변경 내용, 파일 경로와 비밀 저장소를 확인한 뒤 다시 비교하세요.");
      }
    } finally {
      if (active.current === job) {
        active.current = undefined;
        busy(false);
      }
    }
  };
  const disabled = checking || state !== "ready";
  const quit = () => {
    cancel();
    close();
  };
  return (
    <Dialog
      open
      title="Agent Trace 내보내기"
      width={730}
      onOpenChange={(o) => {
        if (!o) quit();
      }}
      footer={
        <>
          <Button onClick={quit}>닫기</Button>
          <Button disabled={disabled} onClick={() => void verify(false)}>
            기록 확인
          </Button>
          <Button variant="primary" disabled={disabled || !ready} onClick={() => void verify(true)}>
            JSON 파일로 저장
          </Button>
        </>
      }
    >
      <div className={s.stack}>
        <p>
          작업 {shown(item.id)} · 기준 {item.baseOid?.slice(0, 12)} · 파일 {item.files.length}개
        </p>
        <p>
          도구가 보고한 변경과 Git에 기록된 범위가 일치하는 경우에만 AI로 표시합니다. 직접 확인한 구간의 기여자를 수정할
          수 있습니다. 수동 지정은 이번 기록에만 적용됩니다.
        </p>
        <p>
          대화 원문과 절대 경로는 넣지 않습니다. 파일 이름과 도구·모델 식별자가 포함될 수 있습니다. Git이나 외부
          서비스에 쓰지 않습니다.
        </p>
        {!item.archived && item.dirty !== false && <p>커밋 전 작업 사본입니다. HEAD는 참고 정보로만 기록합니다.</p>}
        <p>삭제한 줄은 기준 커밋의 위치로 별도 기록합니다. 범위를 알 수 없는 파일에는 불완전 표시를 남깁니다.</p>
        <div className={s.ranges}>
          {item.files.map((file, i) => (
            <details key={file.path} open={item.files.length === 1}>
              <summary>
                {shown(file.path)} · {file.ranges.length}구간
              </summary>
              {file.ranges.map((range, j) => {
                const key = traceIndex(item, i, j);
                const label = range.newCount
                  ? rangeName(range.newStart, range.newCount)
                  : "삭제 전 " + rangeName(range.oldStart, range.oldCount);
                const match = !file.reason && !file.conflicted && attributed(range) === "ai";
                return (
                  <label className={s.line} key={key}>
                    {label}
                    <select
                      aria-label={shown(file.path) + " " + label + " 기여자"}
                      value={annotations.get(key) ?? ""}
                      disabled={disabled}
                      onChange={(e) => update(key, e.target.value)}
                    >
                      <option value="">{match ? "도구 보고와 일치 · AI" : "확인 불가"}</option>
                      <option value="human">사용자가 작성</option>
                      <option value="mixed">사용자와 AI가 함께 작성</option>
                      <option value="unknown">기여자 미확인으로 기록</option>
                    </select>
                  </label>
                );
              })}
            </details>
          ))}
        </div>
        <label>
          <input
            type="checkbox"
            disabled={disabled}
            checked={compact}
            onChange={(e) => {
              pick(e.target.checked);
              show(undefined);
              mark(false);
              warn("");
            }}
          />{" "}
          두 자리 버전을 요구하는 스키마용으로 저장
        </label>
        <small>RFC 예제는 0.1.0, 스키마 검사용 표기는 0.1입니다. 두 형식 모두 전체 규격 번호를 함께 기록합니다.</small>
        {checking && <p role="status">변경 상태와 비밀 값을 다시 확인하고 있습니다.</p>}
        {state !== "ready" && <p role="status">연결한 뒤 다시 확인하세요.</p>}
        {message && <p role="alert">{message}</p>}
        {sent && <p role="status">파일 다운로드를 요청했습니다.</p>}
        {ready && (
          <details open>
            <summary>저장할 JSON</summary>
            <pre className={s.json}>{ready.text}</pre>
          </details>
        )}
      </div>
    </Dialog>
  );
}
