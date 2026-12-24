import { useParams } from "@tanstack/react-router";
import { useRef, useState } from "react";
import { useRpcQuery } from "../../../rpc/query";
import { useStartSource } from "../../../shell/startSource";
import { Button, EmptyState, Tabs, useToasts } from "../../../ui";
import { useKeptScroll } from "../../../workbench/kept";
import { closeTargets, requestFocus } from "../../../workbench/open";
import { usePane } from "../../../workbench/pane";
import { targetKey } from "../../../workbench/target";
import { FolderView } from "../../folders/FolderView";
import { useProjectData } from "../../projects/ProjectData";
import { openPopout } from "../../terminal/popout";
import { ShellElsewhere } from "../../terminal/ShellElsewhere";
import { useShellPlace } from "../../terminal/shown";
import { takePane } from "../../terminal/shownPlaces";
import { TerminalView } from "../../terminal/TerminalView";
import { usePopoutTitle } from "../../terminal/usePopoutTitle";
import { useSessions } from "../../terminal/useSessions";
import { useAgentsData } from "../hooks";
import { type AgentTask, stateLabel, taskFolder, taskPlace, toolLabel } from "../model";
import { useAgentsUi } from "../ui";
import { AgentActions } from "./AgentActions";
import { AgentHeader } from "./AgentHeader";
import { ChangesTab } from "./ChangesTab";
import { CommitsTab } from "./CommitsTab";
import { Compose } from "./Compose";
import s from "./Detail.module.css";
import { holdUser } from "./holdUser";
import { InstructionsTab } from "./InstructionsTab";
import { QueryError } from "./QueryError";
import { RunTab, useAgentRuns } from "./RunTab";

/** Commits and test runs compare with a base branch, so a task without one has neither. */
function tabsOf(task: AgentTask) {
  return [
    { id: "terminal", label: "터미널" },
    { id: "files", label: "파일" },
    { id: "changes", label: "변경" },
    ...(task.baseBranch !== null
      ? [
          { id: "commits", label: "커밋" },
          { id: "run", label: "실행" },
        ]
      : []),
    { id: "instructions", label: "지시" },
  ];
}
/** The shell of an open task, which one place of the window shows at a time. */
function TaskShell(props: { id: string; focusRequest?: number; mayFocus?: () => boolean }) {
  const { key: paneKey } = usePane();
  const place = useShellPlace(props.id, "agent");
  const takeHere = () => {
    place.take();
    // The button goes with the notice: the frame holds the focus until the screen is ready for it.
    if (paneKey) requestFocus(paneKey);
  };
  if (place.elsewhere) return <ShellElsewhere at={place.elsewhere} from="agent" onTake={takeHere} />;
  return place.here ? <TerminalView {...props} /> : null;
}

export function AgentDetail({
  id,
  data,
  popout = false,
}: {
  id: string;
  data: ReturnType<typeof useAgentsData>;
  /** Shown in its own popout window rather than a pane of the main window. */
  popout?: boolean;
}) {
  const detail = useRpcQuery("agents.get", { id });
  const listed = data.tasks.find((task) => task.id === id);
  const task = detail.data ?? listed;
  const projects = useProjectData();
  const home = useRpcQuery("system.info", {}).data?.homeDir;
  const sessions = useSessions({ enabled: !!task });
  const storedTab = useAgentsUi((state) => state.detailTabs[id]);
  const tabs = task ? tabsOf(task) : [];
  const tab = storedTab && tabs.some((item) => item.id === storedTab) ? storedTab : "terminal";
  const setTab = (next: string) => useAgentsUi.getState().setDetailTab(id, next);
  const [focus, setFocus] = useState<number>();
  // Asked for by the buttons that point to the terminal; a tab picked by hand carries no request.
  const [terminalFocus, setTerminalFocus] = useState<number>();
  // The pane's own request: the shell takes it if it is still wanted, and it outdates the buttons'.
  const { id: paneId, key: paneKey, active, focusRequest: paneFocus, holdsFocus } = usePane();
  const [seenFocus, setSeenFocus] = useState(paneFocus);
  // Of a [재개] or [새 대화로 시작]: its answer moves the user only if they stayed.
  const held = useRef<() => boolean>(undefined);
  const mayFocus = useRef<() => boolean>(undefined);
  if (seenFocus !== paneFocus) {
    setSeenFocus(paneFocus);
    setTerminalFocus(undefined);
  }
  const contentScroll = useKeptScroll(`detail:${tab}`);
  usePopoutTitle(task ? `${task.title} · ${stateLabel(task.state, task.firstInstruction)}` : "에이전트 작업", popout);
  // Merging or discarding removes a work folder, so a closed one is no place to start from. A tidied
  // task keeps its files.
  const folderGone = task?.location === "worktree" && task.state === "closed" && task.closedHow !== "archived";
  useStartSource("page", active && task && !folderGone ? { kind: "folder", path: task.workdir } : undefined);
  const sessionAlive =
    !!task?.terminalId && sessions.items.some((session) => session.id === task.terminalId && session.alive);
  if (!task)
    return detail.error ? (
      <>
        <QueryError query={detail} />
        {paneKey && detail.error.code === "agents.not_found" && (
          <Button onClick={() => void closeTargets([targetKey({ kind: "agent", id })])}>닫기</Button>
        )}
      </>
    ) : (
      <EmptyState title="에이전트 작업을 불러오는 중…" />
    );
  if (task.closedHow === "archived")
    return <EmptyState title="목록에서 정리한 작업입니다" body="작업 파일과 Git 브랜치를 보존했습니다." />;
  const instruct = () => setFocus((previous) => (previous ?? 0) + 1);
  // Going to the terminal tab asks for the shell here, as opening the task does.
  const takeTerminal = () => {
    if (paneId !== undefined) takePane(paneId);
  };
  const showTerminal = () => {
    mayFocus.current = undefined;
    takeTerminal();
    setTab("terminal");
    setTerminalFocus((previous) => (previous ?? 0) + 1);
  };
  const selectTab = (next: string) => {
    if (next === "terminal") takeTerminal();
    setTab(next);
    setTerminalFocus(undefined);
  };
  const pressResume = () => {
    selectTab("terminal");
    held.current = holdUser(paneKey);
  };
  const resumed = () => {
    if (!held.current?.()) return;
    mayFocus.current = held.current;
    setTerminalFocus((previous) => (previous ?? 0) + 1);
  };
  // Only a folder outside any project's rules may become a project: Devbox never removes it.
  const canRegister = task.location === "managed" || task.location === "directory";
  const folderView = (only: "files" | "changes") => (
    <div className={s.folder}>
      <FolderView
        target={{ task: id }}
        only={only}
        canRegister={canRegister}
        // Closing may remove a work folder; one that was kept opens as usual.
        goneText={folderGone ? "작업 폴더가 없거나 열 수 없습니다." : undefined}
      />
    </div>
  );
  return (
    <article className={s.detail} aria-label="에이전트 작업 상세">
      <AgentHeader
        task={task}
        place={taskPlace(task, projects.data?.items, home)}
        folder={taskFolder(task, home)}
        toolName={toolLabel(data.profiles.data?.items, task.profile)}
        now={data.now}
        resource={data.resources.get(id)}
        behind={data.stats.get(id)?.behind}
        popout={popout}
      />
      <QueryError query={detail} />
      <QueryError query={sessions} />
      <AgentActions
        task={task}
        sessionAlive={sessionAlive}
        sessionKnown={!!sessions.data}
        onInstruct={instruct}
        onResumePress={pressResume}
        onResume={resumed}
        onShowTerminal={showTerminal}
        onTest={(runId) => {
          useAgentRuns.getState().set(id, runId);
          setTab("run");
        }}
      />
      <Tabs
        items={tabs}
        active={tab}
        onSelect={selectTab}
        actions={
          <Button
            size="sm"
            onClick={() =>
              void openPopout("agent", id).catch(() =>
                useToasts.getState().push({ tone: "danger", title: "새 창을 열지 못했습니다" }),
              )
            }
          >
            새 창으로
          </Button>
        }
      />
      <div
        ref={contentScroll}
        className={s.content}
        role="tabpanel"
        aria-label={tabs.find((item) => item.id === tab)?.label}
      >
        {tab === "terminal" &&
          (task.terminalId ? (
            <div className={s.terminal}>
              {task.state === "closed" ? (
                <TerminalView id={task.terminalId} readOnly />
              ) : (
                <TaskShell
                  id={task.terminalId}
                  focusRequest={terminalFocus ?? paneFocus}
                  mayFocus={terminalFocus === undefined ? holdsFocus : mayFocus.current}
                />
              )}
            </div>
          ) : (
            <EmptyState
              title="연결된 터미널이 없습니다"
              body={
                task.state === "closed"
                  ? "닫힌 작업의 기록을 확인하세요."
                  : task.reason === "claude_conversation_missing"
                    ? "[새 대화로 시작]을 선택하면 이 폴더에서 Claude Code를 엽니다."
                    : "재개하면 터미널을 다시 엽니다."
              }
            />
          ))}
        {tab === "files" && folderView("files")}
        {tab === "changes" &&
          (task.baseBranch === null ? (
            folderView("changes")
          ) : (
            <ChangesTab
              agentId={id}
              closed={task.state === "closed"}
              worktreePath={task.worktreePath}
              onQuote={instruct}
            />
          ))}
        {tab === "commits" && <CommitsTab agentId={id} />}
        {tab === "run" && <RunTab task={task} />}
        {tab === "instructions" && <InstructionsTab task={task} />}
      </div>
      {task.state !== "closed" && (
        <Compose
          agentId={id}
          agentState={task.state}
          disabled={!sessionAlive || task.toolExited}
          focusRequest={focus}
          onShowTerminal={showTerminal}
        />
      )}
    </article>
  );
}
export function PopoutAgent() {
  const data = useAgentsData();
  const { id } = useParams({ strict: false }) as { id?: string };
  return id ? (
    <AgentDetail key={id} id={id} data={data} popout />
  ) : (
    <EmptyState title="에이전트 작업을 찾을 수 없습니다" />
  );
}
