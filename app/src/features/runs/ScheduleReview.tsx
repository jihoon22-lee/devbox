import { useQueryClient } from "@tanstack/react-query";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import type { RunDef, SchedulePreviewed } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { pacersOf, useRpcMutation } from "../../rpc/query";
import { useRpc } from "../../rpc/RpcProvider";
import { Banner, Button, Dialog } from "../../ui";
import { visibleTrustText as visible, visibleTrustNote } from "../projects/visibleTrustText";
import { dayText, missedLabel, restartLabel } from "./runPresentation";
import s from "./ScheduleReview.module.css";

/**
 * Shows everything a personal schedule runs and lets the user confirm it. The daemon runs it only while
 * that stays as it was confirmed.
 */
export function ScheduleReview({ id, onClose }: { id: string; onClose: () => void }) {
  const client = useRpc();
  const qc = useQueryClient();
  const use = useRpcMutation("runtime.schedule_use");
  // Not a cached query: one that reads again by itself would change what is confirmed under the user's
  // eyes. The digest is sent out of the same object that is on the screen.
  const [preview, setPreview] = useState<SchedulePreviewed>();
  const [changed, setChanged] = useState(false);
  const [error, setError] = useState<RpcError>();
  const [sending, setSending] = useState(false);
  const reading = useRef<AbortController>(undefined);
  const close = useRef<HTMLButtonElement>(null);

  const read = async () => {
    reading.current?.abort();
    const mine = new AbortController();
    reading.current = mine;
    setPreview(undefined);
    setError(undefined);
    try {
      const next = await client.call("runtime.schedule_preview", { id }, { signal: mine.signal });
      if (!mine.signal.aborted) setPreview(next);
    } catch (failure) {
      if (!mine.signal.aborted) setError(asError(failure));
    }
  };
  // biome-ignore lint/correctness/useExhaustiveDependencies: Read once when the window opens; `id` is its key.
  useEffect(() => {
    void read();
    return () => reading.current?.abort();
  }, []);
  // The pressed button was off meanwhile and has lost the focus. It does not get it back: a key that is
  // still held down must not confirm what nobody has read.
  useEffect(() => {
    if (error || (changed && preview)) close.current?.focus({ preventScroll: true });
  }, [error, changed, preview]);

  const confirm = async () => {
    if (!preview || sending) return;
    setSending(true);
    setError(undefined);
    try {
      await use.mutateAsync({ id: preview.schedule.id, digest: preview.digest });
      for (const pacer of pacersOf(qc, ["runtime.overview"])) pacer.now();
      onClose();
    } catch (failure) {
      const error = asError(failure);
      setSending(false);
      if (error.code !== "runtime.schedule_changed") return setError(error);
      setChanged(true);
      void read();
    }
  };

  return (
    <Dialog
      open
      title="예약 사용"
      width={680}
      onOpenChange={(open) => {
        if (!open && !sending) onClose();
      }}
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        close.current?.focus({ preventScroll: true });
      }}
      footer={
        <>
          <Button ref={close} disabled={sending} onClick={onClose}>
            닫기
          </Button>
          <Button variant="primary" disabled={!preview || sending} onClick={() => void confirm()}>
            예약 사용
          </Button>
        </>
      }
    >
      {changed && <Banner tone="warn">그사이 내용이 바뀌었습니다. 다시 확인해 주세요.</Banner>}
      {error && (
        <Banner tone="danger" actions={!preview && <Button onClick={() => void read()}>다시 시도</Button>}>
          {messageText(error.code, error.detail, error.diagnosticId)}
        </Banner>
      )}
      {!preview && !error && <p role="status">예약 내용을 불러오는 중…</p>}
      {preview && <Content preview={preview} />}
    </Dialog>
  );
}

const asError = (failure: unknown) => (failure instanceof RpcError ? failure : new RpcError("internal"));

/** Everything the digest stands for (`crates/runtime/src/schedule_digest.rs`), whole and in its order. */
function Content({ preview: { schedule, steps, nextMs } }: { preview: SchedulePreviewed }) {
  return (
    <div className={s.review}>
      <p>{visibleTrustNote}</p>
      <dl>
        <dt>예약</dt>
        <dd>{visible(schedule.id)}</dd>
        <dt>예약한 작업</dt>
        <dd>{visible(schedule.task)}</dd>
      </dl>
      <section aria-label="실행 순서">
        <h3>실행 순서</h3>
        <ol>
          {steps.map((step) => (
            <li key={step.id}>
              <Step step={step} />
            </li>
          ))}
        </ol>
      </section>
      <dl>
        <dt>주기</dt>
        <dd>
          {visible(schedule.cron)}
          <Names empty="다음 없음" names={nextMs.map((ms) => `다음 ${whenText(ms)}`)} />
        </dd>
        <dt>시간대</dt>
        <dd>{schedule.tz === null ? "이 PC의 시간대" : visible(schedule.tz)}</dd>
        <dt>놓친 예약</dt>
        <dd>
          {missedLabel[schedule.missed]}
          <p>Devbox가 꺼져 있거나 PC가 절전이던 동안 지난 예약에 적용합니다.</p>
        </dd>
      </dl>
      <p>
        여기 적힌 내용이 바뀌면 실행하지 않고 알립니다. 명령이 부르는 파일의 내용, 비밀 값, 셸 환경 변수, 이 PC의
        시간대가 바뀌는 것은 확인하지 않습니다. 이미 실행 중인 선행 서비스는 다시 시작하지 않고 그대로 씁니다.
      </p>
    </div>
  );
}

function Step({ step }: { step: RunDef }): ReactNode {
  // Nothing depends on a schedule.
  if (step.kind === "schedule") return null;
  const env = Object.entries(step.env);
  return (
    <>
      <h4>
        {step.kind === "service" ? "서비스" : "작업"} · {visible(step.id)}
      </h4>
      <pre>{visible(step.command)}</pre>
      <dl>
        <dt>폴더</dt>
        <dd>{step.cwd ? visible(step.cwd) : "없음"}</dd>
        {/* Personal work has neither today, and the digest stands for them should it ever. */}
        {step.target === "windows" && (
          <>
            <dt>실행 대상</dt>
            <dd>Windows</dd>
          </>
        )}
        {step.worktree !== null && (
          <>
            <dt>작업 폴더 참조</dt>
            <dd>{visible(step.worktree)}</dd>
          </>
        )}
        <dt>환경 변수</dt>
        <dd>{env.length ? env.map(([name, value]) => <pre key={name}>{visible(`${name}=${value}`)}</pre>) : "없음"}</dd>
        <dt>비밀 이름</dt>
        <dd>
          <Names names={step.secrets.map(visible)} />
        </dd>
        <dt>선행 작업</dt>
        <dd>
          <Names names={step.dependsOn.map(visible)} />
        </dd>
        {step.kind === "service" && (
          <>
            <dt>재시작 정책</dt>
            <dd>
              {restartLabel[step.restart]} · 간격 {step.restartSec}초
            </dd>
            <dt>시작 제한</dt>
            <dd>
              {step.startLimit.intervalSec}초 동안 {step.startLimit.burst}회
            </dd>
            <dt>포트</dt>
            <dd>{step.portsHint.length ? step.portsHint.join(", ") : "없음"}</dd>
            <dt>준비 대기 시간</dt>
            <dd>{step.readyTimeoutSec}초</dd>
          </>
        )}
      </dl>
    </>
  );
}

/** One line each: a name may hold a comma itself. */
function Names({ names, empty = "없음" }: { names: string[]; empty?: string }) {
  if (!names.length) return empty;
  return (
    <ul>
      {names.map((name, index) => (
        // By its place: a name may be there twice.
        <li key={index}>{name}</li>
      ))}
    </ul>
  );
}

/** With its year when that is not this one: a rare schedule runs years apart. */
function whenText(ms: number): string {
  const year = new Date(ms).getFullYear();
  return year === new Date().getFullYear() ? dayText(ms) : `${year}년 ${dayText(ms)}`;
}
