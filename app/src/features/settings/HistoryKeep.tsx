import { useQueryClient } from "@tanstack/react-query";
import { useId, useRef, useState } from "react";
import type { RpcError } from "../../rpc/client";
import type { HistoryKeep as Keep } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { useRpcMutation, useRpcQuery } from "../../rpc/query";
import { Button, Dialog } from "../../ui";
import { asRpcError } from "../agents/chat/submission";
import { ignoreHeld } from "../agents/chat/useHeadSaid";
import { IN_BACKUPS } from "../agents/history/DeleteHistory";

/** Days after its end that a task is kept. `null`: until the user deletes it. */
type Days = Keep["days"];
const CHOICES: Days[] = [null, 30, 90, 180];
const nameOf = (days: Days) => (days === null ? "직접 지울 때까지" : `${days}일`);
const isShorter = (days: Days, than: Days) => days !== null && (than === null || days < than);
const CHANGED = "다른 창에서 보관 기간을 바꿨습니다. 지금 값을 확인하고 필요하면 다시 고르세요.";

/** What a shorter time deletes, before it is chosen. */
function AskShorter({
  days,
  busy,
  problem,
  onConfirm,
  onClose,
}: {
  days: number;
  busy: boolean;
  /** Why it was not changed. */
  problem?: RpcError;
  onConfirm(count: number): void;
  onClose(): void;
}) {
  const id = useId();
  const cancel = useRef<HTMLButtonElement>(null);
  const old = useRpcQuery("agents.history_keep", { days }, { staleTime: 0 });
  // Never the number of an earlier question.
  const counted = old.isFetchedAfterMount && !old.isFetching && !old.error ? old.data : undefined;
  const failed = old.error && !old.isFetching ? old.error : undefined;
  const waits = failed ? "지울 기록을 세지 못해 바꿀 수 없습니다." : counted ? undefined : "지울 기록을 세는 중…";
  const close = () => !busy && onClose();
  const said = failed ?? (busy ? undefined : problem);
  return (
    <Dialog
      open
      title={`보관 기간을 ${nameOf(days)}로 바꿀까요?`}
      onOpenChange={(open) => !open && close()}
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        cancel.current?.focus({ preventScroll: true });
      }}
      footer={
        <>
          <Button ref={cancel} aria-disabled={busy || undefined} onKeyDown={ignoreHeld} onClick={close}>
            취소
          </Button>
          <Button
            variant="danger"
            aria-disabled={busy || !!waits || undefined}
            aria-describedby={waits ? `${id}-waits` : undefined}
            onKeyDown={ignoreHeld}
            onClick={() => !busy && counted && onConfirm(counted.count)}
          >
            {busy ? "바꾸는 중…" : "보관 기간 바꾸기"}
          </Button>
        </>
      }
    >
      <p role="status" id={`${id}-waits`}>
        {waits}
      </p>
      {counted && (
        <>
          <p aria-live="polite">
            끝난 지 {days}일이 지난 기록 {counted.count}개를 지우고, 앞으로 매일 확인해 지웁니다. 되돌릴 수 없습니다.
          </p>
          {counted.skipped > 0 && (
            <p>
              작업 폴더나 브랜치가 남은 {counted.skipped}개는 지금 지우지 않습니다. 폴더와 브랜치가 정리되면 그 기록도
              지웁니다.
            </p>
          )}
        </>
      )}
      <p>{IN_BACKUPS}</p>
      {said && (
        <p role="alert">
          {messageText(said.code, said.detail, said.diagnosticId)}{" "}
          {failed && (
            <Button size="sm" onClick={() => void old.refetch()}>
              다시 시도
            </Button>
          )}
        </p>
      )}
    </Dialog>
  );
}

/** How long past tasks are kept. */
export function HistoryKeep() {
  const id = useId();
  const qc = useQueryClient();
  // No notice tells of the choice of another window.
  const keep = useRpcQuery("agents.history_keep", {}, { staleTime: 0 });
  const store = useRpcMutation("agents.history_keep_set");
  const changing = useRef(false);
  const [busy, setBusy] = useState(false);
  const [asked, setAsked] = useState<{ days: number; expect: Days }>();
  const [problem, setProblem] = useState<RpcError>();
  const [notice, setNotice] = useState("");
  /** One change after the other. */
  const once = async (change: () => Promise<void>) => {
    if (changing.current) return;
    changing.current = true;
    setBusy(true);
    setProblem(undefined);
    setNotice("");
    await change();
    changing.current = false;
    setBusy(false);
  };
  const set = async (days: Days, expect: Days, count?: number) => {
    try {
      const now = await store.mutateAsync({ days, expect, count });
      if (now.days === expect && count !== undefined && now.count > count) {
        // The rule is unchanged. These are the new numbers for the proposed days only.
        qc.setQueryData(["agents.history_keep", { days }], now);
        return;
      }
      qc.setQueryData(["agents.history_keep", {}], now);
      if (now.days !== days) setNotice(CHANGED);
    } catch (error) {
      // A longer time is stored before its tasks are counted.
      const now = await keep.refetch();
      const failure = asRpcError(error);
      if (failure.code === "agents.state_changed") setNotice(CHANGED);
      else if (now.error || now.data?.days !== days) return setProblem(failure);
    }
    setAsked(undefined);
  };
  const choose = (days: Days) => {
    if (!keep.data || days === keep.data.days || changing.current) return;
    const expect = keep.data.days;
    if (days !== null && isShorter(days, expect)) {
      setProblem(undefined);
      setNotice("");
      return setAsked({ days, expect });
    }
    void once(async () => {
      if (days !== null) {
        // The time that is longer than what is seen here may be shorter than what another window chose.
        const { data, error } = await keep.refetch();
        if (error || !data) return;
        if (data.days !== expect) return setNotice(CHANGED);
      }
      await set(days, expect);
    });
  };
  const failed = keep.error ?? (asked === undefined ? problem : undefined);
  return (
    <section aria-label="지난 대화 보관">
      <h3>지난 대화 보관</h3>
      {keep.data && (
        <label>
          지난 대화 보관{" "}
          <select
            value={String(keep.data.days)}
            aria-disabled={busy || undefined}
            aria-describedby={`${id}-where`}
            onChange={(event) => {
              const chosen = event.target.value;
              choose(CHOICES.find((days) => String(days) === chosen) ?? null);
            }}
          >
            {CHOICES.map((days) => (
              <option key={String(days)} value={String(days)}>
                {nameOf(days)}
              </option>
            ))}
          </select>
        </label>
      )}
      <p role="status">
        {busy
          ? "보관 기간을 바꾸는 중…"
          : !keep.data && !keep.error
            ? "보관 기간을 불러오고 지울 기록을 세는 중…"
            : notice}
      </p>
      <p id={`${id}-where`}>
        작업이 끝난 뒤 이 기간이 지나면 기록을 지웁니다. 작업 폴더나 브랜치가 남은 기록은 정리된 뒤에 지웁니다. 이 PC의
        Devbox에만 적용됩니다.
      </p>
      {failed && (
        <p role="alert">
          {keep.error && "보관 기간을 불러오지 못했습니다. "}
          {messageText(failed.code, failed.detail, failed.diagnosticId)}
        </p>
      )}
      {keep.error && <Button onClick={() => void keep.refetch()}>다시 시도</Button>}
      {asked !== undefined && (
        <AskShorter
          days={asked.days}
          busy={busy}
          problem={problem}
          onConfirm={(count) => void once(() => set(asked.days, asked.expect, count))}
          onClose={() => {
            setAsked(undefined);
            setProblem(undefined);
          }}
        />
      )}
    </section>
  );
}
