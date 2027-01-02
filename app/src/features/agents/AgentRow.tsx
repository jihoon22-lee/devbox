import { useQueryClient } from "@tanstack/react-query";
import { Ellipsis } from "lucide-react";
import { createContext, type RefObject, useContext, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Methods, Run } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { useRpcQuery } from "../../rpc/query";
import { usePageVisible } from "../../shell/visibility";
import { Button, Menu, useToasts } from "../../ui";
import { openItems, rowOpener } from "../../workbench/menus";
import { openTarget } from "../../workbench/open";
import { useInterestItems } from "../pins/Interests";
import { failedRun, liveRun } from "../runs/runPresentation";
import { openPopout } from "../terminal/popout";
import { agentTaskKeys } from "./AgentData";
import { AgentStateMark } from "./AgentStateMark";
import s from "./Agents.module.css";
import { ConversationRecovery } from "./ConversationRecovery";
import { useInboxMenu } from "./InboxMenu";
import { displayedState, inboxLabel } from "./inbox";
import { type AgentTask, attentionNote, failureLabel, isChat, ownerProject } from "./model";
import { useTerminalResume } from "./past/ResumeTerminal";
import { TokenMetrics } from "./TokenMetrics";

/** The row's own menu: where to open the task, and its folder while it is open. */
function RowMenu({ task }: { task: AgentTask }) {
  const interest = useInterestItems();
  const inbox = useInboxMenu(task.inbox);
  return (
    <>
      <Menu
        onOpenChange={inbox.onOpenChange}
        trigger={
          <Button size="sm" variant="ghost" aria-label={`${task.title} 메뉴`}>
            <Ellipsis size={14} aria-hidden="true" />
          </Button>
        }
        items={[
          ...inbox.items,
          ...interest({ kind: "agent", id: task.id }),
          ...openItems({ kind: "agent", id: task.id }),
          {
            label: "새 창으로",
            onSelect: () =>
              void openPopout("agent", task.id).catch(() =>
                useToasts.getState().push({ tone: "danger", title: "새 창을 열지 못했습니다" }),
              ),
          },
          ...(task.state !== "closed"
            ? [
                {
                  label: "이 폴더 보기",
                  afterClose: true,
                  onSelect: () => void openTarget({ kind: "folder", task: task.id }),
                },
              ]
            : []),
        ]}
      />
      {inbox.dialog}
    </>
  );
}

function testBadge(run: Run) {
  if (liveRun(run)) return "테스트 실행 중";
  if (failedRun(run)) return "테스트 실패";
  if (run.state === "stopped") return "테스트 중지됨";
  if (run.state === "exited" && run.exit?.code === 0 && !run.exit.signal && run.exit.attemptId === run.attemptId)
    return "지난 검사 성공 · 현재 코드 확인 필요";
  return "검사 결과 확인 불가";
}

const relative = new Intl.RelativeTimeFormat("ko", { numeric: "auto" });
function age(createdMs: number, now: number) {
  const seconds = Math.max(0, Math.floor((now - createdMs) / 1000));
  return seconds < 60
    ? relative.format(-seconds, "second")
    : seconds < 3600
      ? relative.format(-Math.floor(seconds / 60), "minute")
      : relative.format(-Math.floor(seconds / 3600), "hour");
}
function TaskAge({ createdMs, baseNow }: { createdMs: number; baseNow: number }) {
  const visible = usePageVisible();
  const [clock, setClock] = useState(Date.now);
  const effectiveNow = Math.max(baseNow, clock);
  const recent = effectiveNow - createdMs < 60_000;
  useEffect(() => {
    if (!visible) return;
    setClock(Date.now());
    const timer = setInterval(() => setClock(Date.now()), recent ? 1000 : 60_000);
    return () => clearInterval(timer);
  }, [visible, recent]);
  return <span className={s.muted}>{age(createdMs, effectiveNow)}</span>;
}
/** The task whose row had the focus and goes in the update that is being drawn. The list clears it after each. */
export const FocusLeftContext = createContext<RefObject<string | undefined> | undefined>(undefined);
/** A row that moves to another group is drawn anew there: the focus is of the task and goes along. */
function useMovingFocus(id: string) {
  const button = useRef<HTMLButtonElement>(null);
  const left = useContext(FocusLeftContext);
  useLayoutEffect(() => {
    const el = button.current!;
    if (left?.current === id) el.focus({ preventScroll: true });
    // Runs while the old row is still in the document.
    return () => {
      if (left && document.activeElement === el) left.current = id;
    };
  }, [left, id]);
  return button;
}

export function AgentRow({
  task,
  selected,
  place,
  toolName,
  now,
  stats,
  resources,
}: {
  task: AgentTask;
  selected: boolean;
  place: string;
  toolName: string;
  now: number;
  stats?: Methods["agents.git_stats"]["result"]["items"][number];
  resources?: Methods["agents.resources"]["result"]["items"][number];
}) {
  const resume = useTerminalResume(),
    qc = useQueryClient(),
    pending = useRef(false);
  const row = useRef<HTMLDivElement>(null);
  const opener = useMovingFocus(task.id);
  const [onScreen, setOnScreen] = useState(typeof IntersectionObserver === "undefined");
  const pageVisible = usePageVisible();
  useEffect(() => {
    if (!row.current || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver(([entry]) => setOnScreen(entry?.isIntersecting ?? false));
    observer.observe(row.current);
    return () => observer.disconnect();
  }, []);
  const owner = ownerProject(task);
  const history = useRpcQuery(
    "runtime.runs",
    { projectId: owner ?? "", agentId: task.id, limit: 1 },
    {
      enabled: !!owner && pageVisible && onScreen,
    },
  );
  const latestTest = history.data?.items[0];
  const chat = isChat(task);
  // A conversation is opened again by its own screen, not by resuming a terminal.
  const canResume =
    !chat &&
    task.state !== "closed" &&
    task.state !== "preparing" &&
    (!task.terminalId ||
      task.toolExited ||
      (task.state === "failed" && (task.reason === "session_lost" || task.reason?.startsWith("killed:"))));
  const doResume = async () => {
    if (pending.current) return;
    pending.current = true;
    try {
      const updated = await resume.run(task);
      if (!updated) return;
      qc.setQueryData(["agents.get", { id: task.id }], updated);
      for (const queryKey of agentTaskKeys(task.id)) void qc.invalidateQueries({ queryKey }).catch(() => {});
    } catch {
      /* Typed error is shown in this row. */
    } finally {
      pending.current = false;
    }
  };
  const error = resume.error && messageText(resume.error.code, resume.error.detail, resume.error.diagnosticId);
  // What the task waits on (unless that only restates the state), or why it failed. It sits next to the state
  // name, never in its place, on one line; the title keeps the whole text for when the line cuts it short.
  const note = [
    inboxLabel(task),
    task.state === "failed" || task.reason === "claude_conversation_missing"
      ? failureLabel(task.reason, chat)
      : attentionNote(task),
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    <div ref={row} className={s.row} data-selected={selected || undefined} data-state={task.state}>
      {resume.dialog}
      <div className={s.top}>
        <button
          ref={opener}
          type="button"
          className={s.open}
          aria-current={selected ? "true" : undefined}
          {...rowOpener({ kind: "agent", id: task.id })}
        >
          <span className={s.title}>
            <strong>{task.title}</strong> {task.delegatedBy && <span>맡긴 작업 </span>}
            <TaskAge createdMs={task.createdMs} baseNow={now} />
          </span>{" "}
          <span className={s.muted} title={task.workdir}>
            {place} · {toolName}
            {!chat && (
              <>
                {" "}
                <small className={s.mode}>터미널</small>
              </>
            )}
          </span>{" "}
          <span className={s.status}>
            <AgentStateMark state={displayedState(task)} firstInstruction={task.firstInstruction} />{" "}
            {note && (
              <span className={s.message} title={note}>
                {note}
              </span>
            )}
          </span>{" "}
          <span className={s.metrics}>
            {task.chat?.process === "off" && task.state !== "closed" && task.state !== "failed" && (
              <span>도구 꺼짐</span>
            )}
            {/* A closed conversation has no list in which to settle them. */}
            {task.state !== "closed" && !!task.chat?.waiting && <span>전송 예약 {task.chat.waiting}</span>}
            {task.state !== "closed" && task.chat?.unknown && <span>전달 확인 안 됨</span>}
            {stats && (
              <>
                {stats.changedFiles > 0 && <span>변경 {stats.changedFiles}</span>}
                {(stats.added > 0 || stats.removed > 0) && (
                  <span>
                    +{stats.added} −{stats.removed}
                  </span>
                )}
                {stats.ahead > 0 && <span>커밋 {stats.ahead}</span>}
                {stats.behind > 0 && <span>뒤처짐 {stats.behind}</span>}
              </>
            )}
            {latestTest && <span>{testBadge(latestTest)}</span>}
            {resources?.cpuPercent != null && <span>CPU {resources.cpuPercent.toFixed(1)}%</span>}
            {resources?.memoryBytes != null && <span>메모리 {(resources.memoryBytes / 1048576).toFixed(0)} MB</span>}
            <TokenMetrics tokens={task.tokens} truncated={task.tokensTruncated} />
          </span>
        </button>
        <RowMenu task={task} />
      </div>
      {task.reason === "claude_conversation_missing" ? (
        <ConversationRecovery task={task} />
      ) : (
        canResume && (
          <Button size="sm" disabled={resume.isPending} onClick={() => void doResume()}>
            {resume.isPending ? "재개 중…" : "재개"}
          </Button>
        )
      )}
      {error && <p role="alert">{error}</p>}
    </div>
  );
}
