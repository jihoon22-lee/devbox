import { useQueryClient } from "@tanstack/react-query";
import { ChevronDown } from "lucide-react";
import { type ReactNode, useEffect, useId, useRef, useState } from "react";
import type { RpcError } from "../../../rpc/client";
import type { AgentHistoryEntry, KeptHistory, KeptReason } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation, useRpcQuery } from "../../../rpc/query";
import { useRpc, useRpcSession } from "../../../rpc/RpcProvider";
import { mainWindow } from "../../../shell/mainWindow";
import { Button, Dialog, Menu } from "../../../ui";
import { useCurrentProject } from "../../projects/store";
import { openSettings } from "../../settings/open";
import { useAgentSummary } from "../AgentData";
import agents from "../Agents.module.css";
import { subject } from "../chat/settingView";
import { asRpcError } from "../chat/submission";
import { ignoreHeld } from "../chat/useHeadSaid";
import { DELETED_AT_ONCE } from "../limits";
import { type AgentTask, toolLabel } from "../model";
import s from "./History.module.css";
import { inOneLine } from "./historyText";
import { forget } from "./useForget";

/** What is asked about, as it was when it was asked. */
type Past = Pick<AgentHistoryEntry, "id" | "title" | "profile" | "location" | "projectId"> & {
  closedHow: string | null;
};
interface Props {
  scope?: string;
  items: Past[];
  onClose(): void;
  /** After each part. Also those that the daemon does not have. */
  onDeleted?(ids: string[]): void;
}

interface Question extends Props {
  onRecheck(ids: string[]): void;
}

export const IN_BACKUPS = "앞서 만든 Devbox 백업에는 이 기록이 그대로 있습니다.";
const CLEAN_FIRST = "앱에서 정리할 수 없습니다. 먼저 정리하는 것이 좋습니다.";
const RUNS = "[실행]의 기록";
const WHY: Record<Exclude<KeptReason, "missing">, string> = {
  open: "아직 열려 있어 지우지 않았습니다.",
  ending: "도구를 끝내는 중입니다. 잠시 뒤 다시 하세요.",
  cleaning: "작업 폴더 정리가 끝나지 않았습니다.",
  cleanupUnconfirmed: "작업 폴더나 브랜치 정리가 남아 지우지 않았습니다. 다시 확인해 주세요.",
  children: "실행 중인 맡긴 작업이 있습니다.",
  result: "맡긴 대화가 아직 결과를 받지 않았습니다.",
};
/** What a question about a task that was deleted meanwhile, as in another window, is answered with. */
const GONE = ["agents.task_deleted", "agents.not_found"];
/** Questions about work folders at the same time. */
const LOOKS = 4;

const isImported = (item: Pick<Past, "closedHow">) => item.closedHow === "imported";
const isMissing = ({ reason }: KeptHistory) => reason === "missing";

/** What came of a try. */
interface Outcome {
  /** Of all tries of this question. */
  gone: number;
  /** What is still to be deleted. */
  rest: string[];
  kept: KeptHistory[];
  /** Only warnings visible at the original press may be repeated on a retry. */
  confirmed: ReadonlySet<string>;
  /** Of `rest`, those that may be gone. */
  unsure: number;
  failure?: RpcError;
}

/** Deletes in parts, one after the other. */
function useDelete(onDeleted: Props["onDeleted"], onDone: () => void) {
  const client = useRpc();
  const qc = useQueryClient();
  const remove = useRpcMutation("agents.history_delete");
  const running = useRef(false);
  const [busy, setBusy] = useState<{ done: number; total: number }>();
  const [outcome, setOutcome] = useState<Outcome>();
  const run = async (ids: string[], confirmed: ReadonlySet<string>) => {
    if (running.current) return;
    running.current = true;
    const gone = new Set<string>();
    const kept: KeptHistory[] = [];
    let unsure = 0;
    let failure: RpcError | undefined;
    const took = (deleted: string[], missing: string[] = []) => {
      if (deleted.length) forget(deleted);
      // No notice tells of these.
      if (missing.length) void qc.invalidateQueries({ queryKey: ["agents.history"] });
      const all = [...deleted, ...missing];
      for (const id of all) gone.add(id);
      if (all.length) onDeleted?.(all);
    };
    for (let at = 0; at < ids.length && !failure; at += DELETED_AT_ONCE) {
      setBusy({ done: at, total: ids.length });
      const part = ids.slice(at, at + DELETED_AT_ONCE);
      try {
        const confirmedCleanup = part.filter((id) => confirmed.has(id));
        const answer = await remove.mutateAsync({
          ids: part,
          confirmedCleanup: confirmedCleanup.length ? confirmedCleanup : undefined,
        });
        kept.push(...answer.kept.filter((each) => !isMissing(each)));
        took(
          answer.deleted,
          answer.kept.filter(isMissing).map(({ id }) => id),
        );
      } catch (error) {
        failure = asRpcError(error);
        try {
          // One that fails does not keep the others of its part.
          took((await client.call("agents.deleted", { ids: part })).ids);
        } catch {
          unsure = part.length;
        }
      }
    }
    running.current = false;
    setBusy(undefined);
    const rest = ids.filter((id) => !gone.has(id));
    if (!rest.length) return onDone();
    setOutcome((before) => ({ gone: (before?.gone ?? 0) + gone.size, rest, kept, confirmed, unsure, failure }));
  };
  return { busy, outcome, run };
}

const summary = ({ gone, rest, unsure }: Outcome) =>
  [
    gone && `${gone}개를 지웠습니다.`,
    unsure && `${unsure}개는 지워졌는지 확인하지 못했습니다.`,
    rest.length > unsure && `${rest.length - unsure}개는 지우지 못했습니다.`,
  ]
    .filter(Boolean)
    .join(" ");

/** What the last try left, and why. */
function Left({ outcome: { kept, failure }, alone }: { outcome: Outcome; alone: boolean }) {
  const reasons = (Object.keys(WHY) as (keyof typeof WHY)[]).map((reason) => ({
    reason,
    count: kept.filter((each) => each.reason === reason).length,
  }));
  return (
    <>
      {kept.length > 0 && (
        <ul className={s.stays}>
          {reasons.map(
            ({ reason, count }) =>
              count > 0 && <li key={reason}>{alone ? WHY[reason] : `${count}개: ${WHY[reason]}`}</li>,
          )}
        </ul>
      )}
      {failure && <p role="alert">{messageText(failure.code, failure.detail, failure.diagnosticId)}</p>}
    </>
  );
}

function Ask({
  scope,
  items,
  onClose,
  onDeleted,
  onRecheck,
  confirmed,
  title,
  verb,
  waits,
  problem,
  warning,
  stays,
}: Question & {
  confirmed: string[];
  title: string;
  /** On the button, and while it is done. */
  verb: [string, string];
  /** Why it cannot be answered yet. */
  waits?: string;
  problem?: ReactNode;
  /** Said before all else. */
  warning?: ReactNode;
  stays: ReactNode[];
}) {
  const id = useId();
  const cancel = useRef<HTMLButtonElement>(null);
  const { busy, outcome, run } = useDelete(onDeleted, onClose);
  const held = outcome ? undefined : waits;
  const leave = () => !busy && onClose();
  const press = () => {
    if (busy || held) return;
    if (outcome?.kept.some(({ reason }) => reason === "cleanupUnconfirmed")) return onRecheck(outcome.rest);
    void run(outcome?.rest ?? items.map((item) => item.id), outcome?.confirmed ?? new Set(confirmed));
  };
  const progress = busy && `${verb[1]}${busy.total > 1 ? ` ${busy.done} / ${busy.total}` : ""}`;
  return (
    <Dialog
      open
      title={title}
      onOpenChange={(open) => !open && leave()}
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        cancel.current?.focus({ preventScroll: true });
      }}
      footer={
        <>
          <Button ref={cancel} aria-disabled={!!busy || undefined} onKeyDown={ignoreHeld} onClick={leave}>
            {outcome ? "닫기" : "취소"}
          </Button>
          <Button
            variant="danger"
            aria-disabled={!!busy || !!held || undefined}
            aria-describedby={held ? `${id}-said` : undefined}
            onKeyDown={ignoreHeld}
            onClick={press}
          >
            {busy ? verb[1] : outcome ? "다시 시도" : verb[0]}
          </Button>
        </>
      }
    >
      <div className={s.question}>
        {outcome ? (
          <Left outcome={outcome} alone={items.length === 1} />
        ) : (
          <>
            {items.length > 1 && scope && <p>선택한 범위 · {scope}</p>}
            {warning}
            <p>
              지워지는 것: 제목, 지시와 답, 보낸 그림, 닫을 때 저장한 변경 내용, 찾기 결과, 쓰던 초안, 에이전트 알림.
              되돌릴 수 없습니다.
            </p>
            {stays.length > 0 && (
              <>
                <p id={`${id}-stays`}>남는 것</p>
                <ul className={s.stays} aria-labelledby={`${id}-stays`}>
                  {stays.map((each, index) => (
                    <li key={index}>{each}</li>
                  ))}
                </ul>
              </>
            )}
            <p>따로 저장한 자료 묶음, 노트, 다른 작업 초안에 복사한 내용은 남습니다.</p>
            <p>{IN_BACKUPS}</p>
            {!busy && problem}
          </>
        )}
        <p role="status" id={`${id}-said`}>
          {progress || (outcome ? summary(outcome) : held)}
        </p>
      </div>
    </Dialog>
  );
}

function AskOne({ item, ...rest }: Question & { item: Past }) {
  const { data, error, isFetchedAfterMount, refetch } = useRpcQuery("agents.past", { id: item.id }, { staleTime: 0 });
  const tool = inOneLine(toolLabel(useAgentSummary()?.profiles.data?.items, item.profile));
  const imported = isImported(item);
  // Not what was read before this was asked: it may have changed since.
  const past = isFetchedAfterMount ? data : undefined;
  const { folder, branch, record, cleanup } = past?.leaves ?? {};
  const { carryOn } = past ?? {};
  const target = folder && !branch ? "작업 폴더를" : branch && !folder ? "브랜치를" : "작업 폴더와 브랜치를";
  // The tool has none.
  const without = !record && carryOn?.state === "no" && ["recordGone", "neverUsed"].includes(carryOn.reason);
  const project = item.projectId;
  const cleanUp = () => {
    useCurrentProject.getState().set(project!);
    openSettings("agents");
    rest.onClose();
  };
  const stays = [
    imported && !without && `${tool}의 원래 대화는 그대로 남습니다.`,
    folder && (
      <>
        작업 폴더 <code>{inOneLine(folder)}</code>
      </>
    ),
    branch && (
      <>
        브랜치 <code>{inOneLine(branch)}</code>
      </>
    ),
    record ? (
      <>
        {subject(tool)} 가진 대화 기록(<code>{inOneLine(record)}</code>)
      </>
    ) : (
      !imported && !without && `${subject(tool)} 가진 대화 기록`
    ),
    RUNS,
  ];
  return (
    <Ask
      {...rest}
      confirmed={cleanup ? [item.id] : []}
      title={`${imported ? "이 대화의 연결을 해제할까요?" : "이 기록을 지울까요?"} — ${inOneLine(item.title)}`}
      verb={imported ? ["연결 해제", "연결을 해제하는 중…"] : ["기록 지우기", "지우는 중…"]}
      waits={error ? "남는 것을 확인한 뒤에 지울 수 있습니다." : past ? undefined : "남는 것을 확인하는 중…"}
      problem={
        error && (
          <p role="alert">
            {messageText(error.code, error.detail, error.diagnosticId)}{" "}
            <Button size="sm" onClick={() => void refetch()}>
              다시 시도
            </Button>
          </p>
        )
      }
      warning={
        cleanup && (
          <>
            <p className={agents.problem}>
              지우면 이 {target} {CLEAN_FIRST}
            </p>
            {project && mainWindow() && (
              <Button size="sm" className={s.cleanUp} onClick={cleanUp}>
                정리하러 가기
              </Button>
            )}
          </>
        )
      }
      stays={past ? stays.filter(Boolean) : []}
    />
  );
}

/** Which of `items` have a work folder that can still be cleaned up: only the tasks themselves tell. */
function useCleanups(items: Past[]) {
  const { client, state } = useRpcSession();
  // A folder that was archived is the user's.
  const [ids] = useState(() =>
    items.filter((item) => item.location === "worktree" && item.closedHow !== "archived").map((item) => item.id),
  );
  const [asked, setAsked] = useState(ids);
  const [answers, setAnswers] = useState<Record<string, "left" | "none" | "unread">>({});
  useEffect(() => {
    if (state !== "ready") return;
    const stop = new AbortController();
    const waiting = [...asked];
    const look = async () => {
      for (let id = waiting.shift(); id !== undefined; id = waiting.shift()) {
        const answer = await client
          .call("agents.past", { id }, { signal: stop.signal })
          .then(({ leaves }) => (leaves.cleanup ? "left" : "none"))
          .catch((error) => (GONE.includes(asRpcError(error).code) ? "none" : "unread"));
        if (stop.signal.aborted) return;
        setAnswers((all) => ({ ...all, [id]: answer }));
      }
    };
    for (let i = 0; i < LOOKS; i++) void look();
    return () => stop.abort();
  }, [client, state, asked]);
  const having = (answer: string) => ids.filter((id) => answers[id] === answer);
  const unread = having("unread");
  return {
    total: ids.length,
    looked: ids.filter((id) => answers[id]).length,
    left: having("left"),
    unread: new Set(unread),
    again: () => {
      setAnswers((all) => Object.fromEntries(Object.entries(all).filter(([, answer]) => answer !== "unread")));
      setAsked(unread);
    },
  };
}

function AskMany(props: Question) {
  const { total, looked, left, unread, again } = useCleanups(props.items);
  const known = looked === total;
  const items = props.items.filter(({ id }) => !unread.has(id));
  return (
    <Ask
      {...props}
      items={items}
      confirmed={left}
      title={`${items.length}개의 기록을 지울까요?`}
      verb={[known ? `기록 ${items.length}개 지우기` : "기록 지우기", "지우는 중…"]}
      waits={
        !known
          ? `정리가 남은 작업을 확인하는 중… ${looked} / ${total}`
          : !items.length
            ? "작업 폴더나 브랜치 정리가 남았는지 다시 확인해 주세요."
            : undefined
      }
      warning={
        known &&
        left.length > 0 && (
          <p className={agents.problem}>
            작업 폴더나 브랜치 정리가 남은 작업이 {left.length}개 있습니다. 지우면 남은 폴더나 브랜치를 {CLEAN_FIRST}
          </p>
        )
      }
      problem={
        known &&
        unread.size > 0 && (
          <p role="alert">
            {unread.size}개는 작업 폴더나 브랜치 정리가 남았는지 확인하지 못했습니다. 이번에는 제외합니다.{" "}
            <Button size="sm" onClick={again}>
              다시 확인
            </Button>
          </p>
        )
      }
      stays={["작업 폴더", "브랜치", "도구가 가진 대화 기록", RUNS]}
    />
  );
}

/** Asks, then deletes. `items` stay the ones that were asked about. */
export function DeleteHistory(props: Props) {
  const [{ items, round }, setQuestion] = useState({ items: props.items, round: 0 });
  const onRecheck = (ids: string[]) => {
    const rest = new Set(ids);
    setQuestion({ items: items.filter(({ id }) => rest.has(id)), round: round + 1 });
  };
  const question = { ...props, items, onRecheck };
  return items.length === 1 ? (
    <AskOne key={round} {...question} item={items[0]!} />
  ) : (
    <AskMany key={round} {...question} />
  );
}

/** Of a closed task. An open one has none. */
export function DeleteMenu({ task }: { task: AgentTask }) {
  const [asked, setAsked] = useState<AgentTask>();
  if (task.state !== "closed") return null;
  return (
    <>
      <Menu
        trigger={
          <Button size="sm">
            더 보기 <ChevronDown size={14} aria-hidden="true" />
          </Button>
        }
        items={[
          {
            label: isImported(task) ? "연결 해제" : "기록 지우기",
            danger: true,
            afterClose: true,
            onSelect: () => setAsked(task),
          },
        ]}
      />
      {asked && <DeleteHistory items={[asked]} onClose={() => setAsked(undefined)} />}
    </>
  );
}
