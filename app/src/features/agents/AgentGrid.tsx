import { useEffect, useId, useRef, useState } from "react";
import type { Methods } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { Banner, Button, EmptyState, useToasts } from "../../ui";
import { openTarget } from "../../workbench/open";
import { useOptionalProjectData } from "../projects/ProjectData";
import { scopeOf, useCurrentProject } from "../projects/store";
import { useRowOrder } from "../rowOrder";
import { TerminalView } from "../terminal/deferredTerminal";
import { openPopout } from "../terminal/popout";
import { usePopoutTitle } from "../terminal/usePopoutTitle";
import { useAgentSummary } from "./AgentData";
import { AgentEmpty } from "./AgentEmpty";
import { AgentFilterBar } from "./AgentFilterBar";
import s from "./AgentGrid.module.css";
import { AgentStateMark } from "./AgentStateMark";
import { QueryError } from "./detail/QueryError";
import { useAgentsData } from "./hooks";
import { displayedState, inboxLabel } from "./inbox";
import { type AgentTask, attentionNote, filterTasks, isAgentFilterActive, isChat, taskPlace, toolLabel } from "./model";
import { useAgentsUi } from "./ui";

type GitStat = Methods["agents.git_stats"]["result"]["items"][number];

function Tile({
  task,
  Preview,
  place,
  toolName,
  stat,
  onOpen,
}: {
  task: AgentTask;
  Preview: ReturnType<typeof TerminalView.useScreen>["View"];
  place: string;
  toolName: string;
  stat?: GitStat;
  onOpen: (id: string) => void;
}) {
  const cell = useRef<HTMLDivElement>(null);
  const id = useId();
  const [width, setWidth] = useState(1000);
  useEffect(() => {
    const el = cell.current;
    if (!el) return;
    const resize = new ResizeObserver(([entry]) => {
      if (entry && entry.contentRect.width > 0) setWidth(entry.contentRect.width);
    });
    const initial = el.getBoundingClientRect().width;
    if (initial > 0) setWidth(initial);
    resize.observe(el);
    return () => resize.disconnect();
  }, []);
  const note = [inboxLabel(task), attentionNote(task)].filter(Boolean).join(" · ");
  const statParts: string[] = [];
  if (stat && stat.ahead > 0) statParts.push(`커밋 ${stat.ahead}`);
  if (stat && (stat.added > 0 || stat.removed > 0)) statParts.push(`+${stat.added} −${stat.removed}`);
  return (
    <div ref={cell} className={s.cell} data-state={task.state}>
      <div className={s.terminal} aria-hidden="true" inert>
        {isChat(task) ? (
          <p>대화로 실행하는 작업입니다</p>
        ) : task.terminalId ? (
          Preview && <Preview id={task.terminalId} readOnly scale={Math.max(0.75, width / 1000)} />
        ) : (
          <p>{task.state === "preparing" ? "터미널을 준비하는 중…" : "연결된 터미널이 없습니다"}</p>
        )}
      </div>
      {/* The name is what tiles are found by; the state and project · tool reach a screen reader as the
          description, from two ids so that the title is not read twice. */}
      <button
        type="button"
        className={s.cover}
        aria-label={isChat(task) ? `${task.title} 대화 열기` : `${task.title} 터미널 미리보기`}
        aria-describedby={`${id}-state ${id}-source${note ? ` ${id}-note` : ""}`}
        onClick={() => onOpen(task.id)}
      >
        <span className={s.caption}>
          <span className={s.heading}>
            <strong>{task.title}</strong>
            <AgentStateMark id={`${id}-state`} state={displayedState(task)} firstInstruction={task.firstInstruction} />
          </span>
          {note && (
            <span id={`${id}-note`} className={s.note} title={note}>
              {note}
            </span>
          )}
          <span id={`${id}-source`} className={s.source} title={task.workdir}>
            {place} · {toolName}
            {statParts.length > 0 ? ` · ${statParts.join(" · ")}` : ""}
          </span>
        </span>
      </button>
    </div>
  );
}
export function AgentGrid({
  tasks,
  stats,
  home,
  onOpen,
}: {
  tasks: AgentTask[];
  stats?: Map<string, GitStat>;
  /** The WSL home folder, written as `~` in a folder task's path. */
  home?: string;
  onOpen: (id: string) => void;
}) {
  // The shell's shared project and profile lists, with the agent list's fallbacks when one is missing.
  const projects = useOptionalProjectData();
  const profiles = useAgentSummary()?.profiles.data?.items;
  const scope = scopeOf(useCurrentProject());
  const filter = useAgentsUi((state) => state.filter);
  const resetFilter = useAgentsUi((state) => state.resetFilter);
  const openTasks = tasks.filter((task) => task.state !== "closed");
  const filterActive = isAgentFilterActive(filter, scope);
  const matches = filterActive ? filterTasks(openTasks, filter, scope) : openTasks;
  const order = useRowOrder(matches, (task) => task.id, JSON.stringify([filter, filter.place === "current" && scope]));
  const visibleTasks = order.rows;
  const previews = visibleTasks.some((task) => !isChat(task) && !!task.terminalId);
  const { View: Preview, retry } = TerminalView.useScreen(previews);
  const columns = visibleTasks.length < 5 ? 2 : visibleTasks.length < 10 ? 3 : 4;
  return (
    <div className={s.wrap}>
      <div className={s.toolbar}>
        {(openTasks.length > 0 || filterActive) && (
          <AgentFilterBar tasks={openTasks} profiles={profiles} includeClosed={false} />
        )}
        {previews && !Preview && !retry && <span role="status">터미널 미리보기를 여는 중…</span>}
        <Button
          size="sm"
          onClick={() =>
            void openPopout("agents-grid").catch(() =>
              useToasts.getState().push({ tone: "danger", title: "새 창을 열지 못했습니다" }),
            )
          }
        >
          새 창으로
        </Button>
      </div>
      {previews && retry && (
        <Banner
          tone="danger"
          actions={
            <Button size="sm" onClick={retry}>
              터미널 미리보기 다시 시도
            </Button>
          }
        >
          터미널 미리보기를 불러오지 못했습니다.
        </Banner>
      )}
      {!openTasks.length ? (
        // It reads the shared lists, so only an empty grid needs them.
        <AgentEmpty />
      ) : !matches.length ? (
        <EmptyState
          title="조건에 맞는 에이전트 작업이 없습니다"
          action={
            <Button size="sm" onClick={resetFilter}>
              필터 초기화
            </Button>
          }
        />
      ) : (
        <section
          {...order.handlers}
          aria-label="에이전트 터미널 격자"
          className={s.grid}
          style={{ gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` }}
        >
          {visibleTasks.map((task) => (
            <Tile
              key={task.id}
              task={task}
              Preview={Preview}
              place={taskPlace(task, projects?.data?.items, home)}
              toolName={toolLabel(profiles, task.profile)}
              stat={stats?.get(task.id)}
              onOpen={onOpen}
            />
          ))}
        </section>
      )}
      {order.controls}
    </div>
  );
}
/** The grid once the tasks are read. */
function ListedGrid({ onOpen }: { onOpen: (id: string) => void }) {
  const data = useAgentsData("list");
  const home = useRpcQuery("system.info", {}).data?.homeDir;
  if (data.list.error) return <QueryError query={data.list} />;
  if (!data.list.data) return <p role="status">에이전트 작업을 불러오는 중…</p>;
  return (
    <AgentGrid tasks={data.groups.flatMap((group) => group.items)} stats={data.stats} home={home} onOpen={onOpen} />
  );
}

/** A tile looks at its task in another tab; the grid's own tab stays. */
export function GridPane() {
  return <ListedGrid onOpen={(id) => void openTarget({ kind: "agent", id }, { place: "preview" })} />;
}

export function PopoutAgentGrid() {
  usePopoutTitle("에이전트 격자");
  return (
    <ListedGrid
      onOpen={(id) =>
        void openPopout("agent", id).catch(() =>
          useToasts.getState().push({ tone: "danger", title: "새 창을 열지 못했습니다" }),
        )
      }
    />
  );
}
