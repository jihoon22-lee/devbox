import { useLayoutEffect, useRef, useState } from "react";
import type { Methods } from "../../../rpc/gen/rpc";
import { useRpcQuery } from "../../../rpc/query";
import { useVisibleClock } from "../../../shell/visibility";
import { Button, Menu } from "../../../ui";
import { openConnections } from "../../connections/ConnectionsHost";
import { ResourceButton } from "../../runs/TaskResources";
import { useAgentSummary } from "../AgentData";
import { AgentStateMark } from "../AgentStateMark";
import { CompareButton } from "../compare/CompareButton";
import { ContextButton } from "../context/ContextButton";
import { CriteriaButton } from "../criteria/Criteria";
import { DeleteMenu } from "../history/DeleteHistory";
import { useInboxMenu } from "../InboxMenu";
import { displayedState, inboxLabel } from "../inbox";
import type { AgentTask } from "../model";
import { attentionNote, elapsed, failureLabel, isChat, ownerProject } from "../model";
import { PlanButton } from "../plans/WorkPlan";
import { Records } from "../records/Records";
import { TokenMetrics } from "../TokenMetrics";
import { repeatDraft, useAgentsUi } from "../ui";
import { AutomationButton } from "./AutomationButton";
import { CleanupNotice } from "./CleanupNotice";
import s from "./Detail.module.css";
import { openAgentPr } from "./links";
import { TitleEditor } from "./TitleEditor";

function elapsedText(task: AgentTask) {
  const end = task.closedMs ?? Date.now();
  return `경과 ${elapsed(Math.max(0, Math.floor((end - task.createdMs) / 1000)))}`;
}

/** A low pane may start folded. Even an idle task needs a fresh reading when CSS unfolds its head. */
function OpenElapsed({ task }: { task: AgentTask }) {
  const box = useRef<HTMLSpanElement>(null);
  const [shown, setShown] = useState(typeof ResizeObserver === "undefined");
  useLayoutEffect(() => {
    const el = box.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const sizes = new ResizeObserver(([entry]) => {
      if (entry) setShown((entry.borderBoxSize?.[0]?.blockSize ?? entry.contentRect.height) > 0);
    });
    sizes.observe(el);
    return () => sizes.disconnect();
  }, []);
  const works = task.state === "preparing" || task.state === "running";
  useVisibleClock(works && shown ? 1000 : false);
  return <span ref={box}>{elapsedText(task)}</span>;
}

export function AgentHeader({
  task,
  place,
  folder,
  toolName,
  resource,
  behind,
  popout = false,
}: {
  task: AgentTask;
  /** The project or folder the task is shown under (`taskPlace`). */
  place: string;
  /** A folder task's folder (`taskFolder`), named beside a linked project. */
  folder?: string;
  toolName: string;
  resource?: Methods["agents.resources"]["result"]["items"][number];
  behind?: number;
  /** Shown in a popout window, where [같은 지시로 새 작업] is left out. */
  popout?: boolean;
}) {
  const listed = useAgentSummary()?.tasks.find((row) => row.id === task.id);
  const shown = listed ?? task;
  const menu = useInboxMenu(shown.inbox);
  const usage = useRpcQuery("agents.usage", { id: task.id });
  const tokens = usage.data ? usage.data.tokens : task.tokens;
  // A failed conversation's attention says the same as why it failed.
  const note = isChat(task) && task.state === "failed" ? undefined : attentionNote(task);
  return (
    <header className={s.header}>
      <div className={s.heading}>
        <TitleEditor key={task.id} task={task} />
        {/* Open or closed: only fills the new task form with the first prompt, place, project and way of running.
            [시작] starts it.
            Not in a popout: the form opens the new task in the window it started from, which would turn the
            popout into the agents page. */}
        {!popout && (
          <Button
            size="sm"
            className={s.repeat}
            onClick={() => useAgentsUi.getState().setCreating(true, repeatDraft(task))}
          >
            같은 지시로 새 작업
          </Button>
        )}
      </div>
      <div className={s.identity}>
        <AgentStateMark state={displayedState(shown)} firstInstruction={task.firstInstruction} />
        {!isChat(task) && <PlanButton key={`plan-${task.id}`} id={task.id} closed={shown.state === "closed"} />}
        <CriteriaButton key={task.id} id={task.id} closed={shown.state === "closed"} projectId={ownerProject(task)} />
        <ContextButton key={`context-${task.id}`} task={task} />
        <Records key={`records-${task.id}`} task={task} />
        <CompareButton ids={[task.id]} />
        {!popout && <AutomationButton key={`automatic-${task.id}`} task={task} />}
        {!popout && (
          <Button size="sm" onClick={() => openConnections(task.id)}>
            외부 에이전트
          </Button>
        )}
        {shown.inbox && (
          <Menu
            trigger={
              <Button size="sm" aria-label="작업 알림 메뉴">
                {inboxLabel(shown) ?? "작업 알림"}
              </Button>
            }
            items={menu.items}
            onOpenChange={menu.onOpenChange}
          />
        )}
        {menu.dialog}
        <span title={task.workdir}>{place}</span>
        {folder && folder !== place && <span title={task.workdir}>{folder}</span>}
        {(task.branch ?? task.baseBranch) && <span>{task.branch ?? task.baseBranch}</span>}
        <span>{toolName}</span>
      </div>
      <div className={s.metrics}>
        {task.closedMs === null ? <OpenElapsed task={task} /> : <span>{elapsedText(task)}</span>}
        {resource?.cpuPercent != null && <span>CPU {resource.cpuPercent.toFixed(1)}%</span>}
        {resource?.memoryBytes != null && <span>메모리 {(resource.memoryBytes / 1048576).toFixed(0)} MB</span>}
        {task.closedMs === null && <ResourceButton target={{ kind: "agent", id: task.id }} label={task.title} />}
        <TokenMetrics tokens={tokens} truncated={usage.data?.truncated ?? task.tokensTruncated} />
        {behind !== undefined && behind > 0 && <span>뒤처짐 {behind}</span>}
      </div>
      {usage.error && <p role="status">토큰 기록을 다시 확인하지 못했습니다.</p>}
      {task.state === "review" && task.reason === "claude_conversation_missing" && <p>{failureLabel(task.reason)}</p>}
      {task.state === "failed" && <p role="alert">{failureLabel(task.reason, isChat(task))}</p>}
      {note && task.reason !== "claude_conversation_missing" && <p>{note}</p>}
      {task.state === "closed" && (
        <p>
          닫힘 ·{" "}
          {task.closedHow === "merged"
            ? "병합됨"
            : task.closedHow === "pullRequest"
              ? "PR 생성"
              : task.closedHow === "archived"
                ? "목록에서 정리"
                : task.closedHow === "ended" || task.location !== "worktree"
                  ? "끝냄"
                  : "폐기"}{" "}
          · {new Date(task.closedMs ?? task.updatedMs).toLocaleString("ko")}
          {task.prUrl && (
            <Button size="sm" onClick={() => openAgentPr(task.prUrl!)}>
              PR 열기
            </Button>
          )}{" "}
          {/* A conversation has it under its rows. */}
          {!isChat(task) && <DeleteMenu task={task} />}
        </p>
      )}
      {task.closedHow === "ended" && task.worktreePath && (
        <p>
          세션만 끝냈습니다. 작업 폴더({task.worktreePath})와 {task.branch} 브랜치, Git 등록은 그대로 두었습니다.
        </p>
      )}
      {task.cleanupError && <CleanupNotice error={task.cleanupError} projectId={ownerProject(task)} popout={popout} />}
    </header>
  );
}
