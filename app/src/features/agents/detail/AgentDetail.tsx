import { useParams } from "@tanstack/react-router";
import { Fragment, useLayoutEffect, useRef, useState } from "react";
import { useRpcQuery } from "../../../rpc/query";
import { useStartSource } from "../../../shell/startSource";
import { Button, EmptyState, Tabs, useToasts } from "../../../ui";
import { deferredScreen } from "../../../ui/deferredScreen";
import { watchInput } from "../../../workbench/input";
import { useKept, useKeptScroll } from "../../../workbench/kept";
import { usePane } from "../../../workbench/pane";
import { FolderView } from "../../folders/FolderView";
import { type OpenRequest, openRequest } from "../../folders/openRequest";
import { useProjectData } from "../../projects/ProjectData";
import { openPopout } from "../../terminal/popout";
import { takePane } from "../../terminal/shownPlaces";
import { usePopoutTitle } from "../../terminal/usePopoutTitle";
import { useSessions } from "../../terminal/useSessions";
import { requestHandled, useDueRequest } from "../chat/requested";
import { TaskFilesProvider } from "../chat/taskFiles";
import { forgetJump, useJump } from "../chat/useJumpTo";
import { DeleteMenu } from "../history/DeleteHistory";
import { useDeleted } from "../history/deleted";
import { useAgentsData } from "../hooks";
import { type AgentTask, isChat, stateLabel, taskFolder, taskPlace, toolLabel } from "../model";
import { RecoverQuotes } from "../past/MoveNotices";
import { RecoverMove, RecoverWriting } from "../past/RecoverMove";
import { useAgentsUi } from "../ui";
import { AgentActions } from "./AgentActions";
import { AgentHeader } from "./AgentHeader";
import { ChangesTab } from "./ChangesTab";
import { CommitsTab } from "./CommitsTab";
import { Compose } from "./Compose";
import s from "./Detail.module.css";
import { holdUser } from "./holdUser";
import { InstructionsTab } from "./InstructionsTab";
import { MissingTask } from "./MissingTask";
import { OtherDrafts } from "./OtherDrafts";
import { QueryError } from "./QueryError";
import { type Review, ReviewTab } from "./ReviewTab";
import { RunTab, useAgentRuns } from "./RunTab";
import { TaskFold, UnfoldButton, useTaskFold } from "./TaskFold";
import { TerminalTab } from "./TerminalTab";

const ChatTab = deferredScreen("대화", async () => (await import("../chat/ChatTab")).ChatTab);

/** The tab with what was said in a task: a conversation, or one that went on in a terminal. */
const talkOf = (task?: AgentTask) => (!task ? undefined : isChat(task) ? "chat" : task.wasChat ? "past" : undefined);
/** Commits and test runs compare with a base branch, so a task without one has neither. */
function tabsOf(task: AgentTask) {
  const chat = isChat(task);
  return [
    chat ? { id: "chat", label: "대화" } : { id: "terminal", label: "터미널" },
    ...(talkOf(task) === "past" ? [{ id: "past", label: "지난 대화 내용" }] : []),
    { id: "files", label: "파일" },
    { id: "changes", label: "변경" },
    ...(task.baseBranch !== null
      ? [
          { id: "commits", label: "커밋" },
          { id: "run", label: "실행" },
        ]
      : []),
    // A conversation shows its instructions among its items.
    ...(chat ? [] : [{ id: "instructions", label: "지시" }]),
  ];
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
  const deleted = useDeleted((state) => state.has(id)) || detail.error?.code === "agents.task_deleted";
  const task = deleted || detail.error?.code === "agents.not_found" ? undefined : (detail.data ?? listed);
  const projects = useProjectData();
  const home = useRpcQuery("system.info", {}).data?.homeDir;
  const chat = !!task && isChat(task);
  // A conversation has no shell to look for.
  const sessions = useSessions({ enabled: !!task && !chat, shownId: task?.terminalId ?? undefined });
  const storedTab = useAgentsUi((state) => state.detailTabs[id]);
  const tabs = task ? tabsOf(task) : [];
  const tab = storedTab && tabs.some((item) => item.id === storedTab) ? storedTab : (tabs[0]?.id ?? "terminal");
  const setTab = (next: string) => useAgentsUi.getState().setDetailTab(id, next);
  const [review, setReview] = useKept<Review | undefined>(`review:${id}`, undefined);
  const [focus, setFocus] = useState<{ request: number; mayFocus?: () => boolean }>();
  /** The last file a row of the conversation led to, and the tab that shows it. */
  const [asked, setAsked] = useState<{ tab: string; open: OpenRequest }>();
  if (asked?.open.replaceId && tab !== "files") setAsked(undefined);
  // Asked for by the buttons that point to the terminal; a tab picked by hand carries no request.
  const [terminalFocus, setTerminalFocus] = useState<number>();
  // The pane's own request: the shell takes it if it is still wanted, and it outdates the buttons'.
  const { id: paneId, key: paneKey, active, focusRequest: paneFocus, holdsFocus } = usePane();
  // Both counters start at one. Give pane requests a distinct sign so a change of source also refocuses xterm.
  const paneRequest = paneFocus === undefined ? undefined : -paneFocus;
  const [seenFocus, setSeenFocus] = useState(paneFocus);
  // Of a [재개] or [새 대화로 시작]: its answer moves the user only if they stayed.
  const held = useRef<() => boolean>(undefined);
  const mayFocus = useRef<() => boolean>(undefined);
  if (seenFocus !== paneFocus) {
    setSeenFocus(paneFocus);
    setTerminalFocus(undefined);
  }
  const requested = useDueRequest(id);
  /** The row that a found line of a past conversation leads to. */
  const jump = useJump(id);
  const talk = talkOf(task);
  const leads = (chat && requested) || jump;
  // biome-ignore lint/correctness/useExhaustiveDependencies: Once for each notice or line: the user may leave the tab again.
  useLayoutEffect(() => {
    if (!leads || !talk || tab === talk) return;
    setTab(talk);
    // As `selectTab`: the composer that comes with the tab asks for no focus.
    setFocus(undefined);
  }, [leads, talk]);
  const contentScroll = useKeptScroll(`detail:${tab}`);
  const fold = useTaskFold();
  usePopoutTitle(task ? `${task.title} · ${stateLabel(task.state, task.firstInstruction)}` : "에이전트 작업", popout);
  // Merging or discarding removes a work folder, so a closed one is no place to start from. A tidied
  // task keeps its files.
  const folderGone = task?.location === "worktree" && task.state === "closed" && task.closedHow !== "archived";
  useStartSource("page", active && task && !folderGone ? { kind: "folder", path: task.workdir } : undefined);
  const sessionAlive =
    !!task?.terminalId && sessions.items.some((session) => session.id === task.terminalId && session.alive);
  // What was read before says nothing of a task that is not there any more.
  if (deleted || (detail.error && !task))
    return <MissingTask confirmed={deleted} popout={popout} id={id} query={detail} />;
  if (!task) return <EmptyState title="에이전트 작업을 불러오는 중…" />;
  // A conversation can still be read.
  if (task.closedHow === "archived" && !talk)
    return (
      <EmptyState
        title="목록에서 정리한 작업입니다"
        body="작업 파일과 Git 브랜치를 보존했습니다."
        action={<DeleteMenu task={task} />}
      />
    );
  // Asks the composer for the focus: the conversation's in its tab, or the one under the tabs.
  const instruct = () => {
    const allowed = chat ? holdUser(paneKey) : undefined;
    if (chat) setTab("chat");
    // The box is not there while the conversation of before is read.
    else if (tab === "past") setTab("terminal");
    setFocus((previous) => ({ request: (previous?.request ?? 0) + 1, mayFocus: allowed }));
  };
  // Going to the terminal tab asks for the shell here, as opening the task does.
  const takeTerminal = () => {
    if (paneId !== undefined) takePane(paneId);
  };
  const showTerminal = () => {
    takeTerminal();
    // Taking this pane is itself a new shell selection. Watch for changes after it.
    mayFocus.current = holdUser(paneKey);
    setTab("terminal");
    setTerminalFocus((previous) => (previous ?? 0) + 1);
  };
  const selectTab = (next: string) => {
    // Still waiting for an answer of the daemon: the user does not wait for it.
    if (requested) requestHandled(id, requested.version);
    if (jump) forgetJump();
    if (next === "terminal") takeTerminal();
    setTab(next);
    setTerminalFocus(undefined);
    // Or the composer would take the focus each time the conversation's tab comes back.
    setFocus(undefined);
  };
  const showFile = (next: "files" | "changes", path: string, line?: number, replaceId?: string) => {
    if (next === "changes") setReview(undefined);
    setAsked({ tab: next, open: { ...openRequest(path, line), replaceId } });
    selectTab(next);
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
        task={task}
        onQuote={instruct}
        only={only}
        canRegister={canRegister}
        // A look at the conversation in between keeps the file. [변경] opens the folder anew, which may have
        // become a repository.
        kept={chat && only === "files"}
        open={asked?.tab === only ? asked.open : undefined}
        // Closing may remove a work folder; one that was kept opens as usual.
        goneText={folderGone ? "작업 폴더가 없거나 열 수 없습니다." : undefined}
      />
    </div>
  );
  const about = (
    <>
      <AgentHeader
        task={task}
        place={taskPlace(task, projects.data?.items, home)}
        folder={taskFolder(task, home)}
        toolName={toolLabel(data.profiles.data?.items, task.profile)}
        resource={data.resources.get(id)}
        behind={data.stats.get(id)?.behind}
        popout={popout}
      />
      {task.wasChat && task.mode === "cli" && (
        <Fragment key={id}>
          <RecoverQuotes id={id} closed={task.state === "closed"} />
          <RecoverWriting id={id} />
        </Fragment>
      )}
      {(isChat(task) || task.wasChat) && (
        <RecoverMove id={id} terminal={task.mode === "cli" && task.state !== "closed"} />
      )}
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
    </>
  );
  return (
    <article className={chat ? `${s.detail} ${s.conversation}` : s.detail} aria-label="에이전트 작업 상세">
      {chat ? <TaskFold fold={fold}>{about}</TaskFold> : about}
      <OtherDrafts key={id} id={id} />
      <Tabs
        items={tabs}
        active={tab}
        onSelect={selectTab}
        actions={
          <>
            {chat && <UnfoldButton fold={fold} />}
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
          </>
        }
      />
      <div
        // The conversation scrolls itself and keeps its own place.
        ref={tab === talk ? undefined : contentScroll}
        className={tab === "chat" ? `${s.content} ${s.talk}` : s.content}
        role="tabpanel"
        aria-label={tabs.find((item) => item.id === tab)?.label}
      >
        {tab === talk && (
          <TaskFilesProvider
            task={task}
            show={showFile}
            turn={
              chat
                ? (turn) => {
                    setReview({ turn });
                    selectTab("changes");
                  }
                : undefined
            }
          >
            <ChatTab onMoved={showTerminal} task={task} focusRequest={focus?.mayFocus} popout={popout} />
          </TaskFilesProvider>
        )}
        {tab === "terminal" && (
          <TerminalTab
            task={task}
            focusRequest={terminalFocus ?? paneRequest}
            mayFocus={terminalFocus === undefined ? holdsFocus : mayFocus.current}
          />
        )}
        {tab === "files" && folderView("files")}
        {tab === "changes" && (
          <ReviewTab task={task} choice={review} choose={setReview} show={showFile} onQuote={instruct}>
            {task.baseBranch === null ? (
              folderView("changes")
            ) : (
              <ChangesTab
                task={task}
                agentId={id}
                closed={task.state === "closed"}
                worktreePath={task.worktreePath}
                open={asked?.tab === "changes" ? asked.open : undefined}
                onQuote={instruct}
              />
            )}
          </ReviewTab>
        )}
        {tab === "commits" && <CommitsTab agentId={id} />}
        {tab === "run" && <RunTab task={task} onInstruct={instruct} />}
        {tab === "instructions" && <InstructionsTab task={task} />}
      </div>
      {!chat && tab !== "past" && task.state !== "closed" && (
        <Compose
          agentId={id}
          agentState={task.state}
          disabled={!sessionAlive || task.toolExited}
          focusRequest={focus?.request}
          onShowTerminal={showTerminal}
        />
      )}
    </article>
  );
}
export function PopoutAgent() {
  // Shell watches the main window only. A late import must notice typing here even after the field loses focus.
  useLayoutEffect(() => watchInput(window), []);
  const data = useAgentsData();
  const { id } = useParams({ strict: false }) as { id?: string };
  return id ? (
    <AgentDetail key={id} id={id} data={data} popout />
  ) : (
    <EmptyState title="에이전트 작업을 찾을 수 없습니다" />
  );
}
