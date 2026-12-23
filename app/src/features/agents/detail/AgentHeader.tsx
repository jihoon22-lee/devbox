import type { Methods } from "../../../rpc/gen/rpc";
import { useRpcQuery } from "../../../rpc/query";
import { Button } from "../../../ui";
import { AgentStateMark } from "../AgentStateMark";
import type { AgentTask } from "../model";
import { attentionNote, failureLabel, ownerProject, repeatKind } from "../model";
import { TokenMetrics } from "../TokenMetrics";
import { useAgentsUi } from "../ui";
import { CleanupNotice } from "./CleanupNotice";
import s from "./Detail.module.css";
import { openAgentPr } from "./links";
import { TitleEditor } from "./TitleEditor";

function elapsed(seconds: number) {
  const minutes = Math.floor(seconds / 60);
  const hours = Math.floor(minutes / 60);
  if (hours >= 24) return `${Math.floor(hours / 24)}일 ${hours % 24}시간`;
  if (hours > 0) return `${hours}시간 ${minutes % 60}분`;
  return minutes > 0 ? `${minutes}분` : `${seconds}초`;
}
export function AgentHeader({
  task,
  place,
  folder,
  toolName,
  now,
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
  now: number;
  resource?: Methods["agents.resources"]["result"]["items"][number];
  behind?: number;
  /** Shown in a popout window, where [같은 지시로 새 작업] is left out. */
  popout?: boolean;
}) {
  const usage = useRpcQuery("agents.usage", { id: task.id });
  const seconds = Math.max(0, Math.floor(((task.closedMs ?? now) - task.createdMs) / 1000));
  const tokens = usage.data ? usage.data.tokens : task.tokens;
  const note = attentionNote(task);
  return (
    <header className={s.header}>
      <div className={s.heading}>
        <TitleEditor key={task.id} task={task} />
        {/* Open or closed: only fills the new task form with the first prompt, the place and the project. [시작] starts it.
            Not in a popout: the form opens the new task in the window it started from, which would turn the
            popout into the agents page. */}
        {!popout && (
          <Button
            size="sm"
            className={s.repeat}
            onClick={() =>
              useAgentsUi.getState().setCreating(true, {
                prompt: task.prompt,
                kind: repeatKind(task),
                projectId: task.projectId,
                // A folder of its own is made anew; a chosen folder is the same one.
                ...(task.location === "directory" ? { path: task.workdir } : {}),
              })
            }
          >
            같은 지시로 새 작업
          </Button>
        )}
      </div>
      <div className={s.identity}>
        <AgentStateMark state={task.state} firstInstruction={task.firstInstruction} />
        <span title={task.workdir}>{place}</span>
        {folder && folder !== place && <span title={task.workdir}>{folder}</span>}
        {(task.branch ?? task.baseBranch) && <span>{task.branch ?? task.baseBranch}</span>}
        <span>{toolName}</span>
      </div>
      <div className={s.metrics}>
        <span>경과 {elapsed(seconds)}</span>
        {resource?.cpuPercent != null && <span>CPU {resource.cpuPercent.toFixed(1)}%</span>}
        {resource?.memoryBytes != null && <span>메모리 {(resource.memoryBytes / 1048576).toFixed(0)} MB</span>}
        <TokenMetrics tokens={tokens} truncated={usage.data?.truncated ?? task.tokensTruncated} />
        {behind !== undefined && behind > 0 && <span>뒤처짐 {behind}</span>}
      </div>
      {usage.error && <p role="status">토큰 기록을 다시 확인하지 못했습니다.</p>}
      {task.state === "review" && task.reason === "claude_conversation_missing" && <p>{failureLabel(task.reason)}</p>}
      {task.state === "failed" && <p role="alert">{failureLabel(task.reason)}</p>}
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
          )}
        </p>
      )}
      {task.cleanupError && <CleanupNotice error={task.cleanupError} projectId={ownerProject(task)} popout={popout} />}
    </header>
  );
}
