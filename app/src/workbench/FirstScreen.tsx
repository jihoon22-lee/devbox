import { Bot, SquareTerminal } from "lucide-react";
import { type ReactNode, useEffect, useId, useRef } from "react";
import { useAgentData } from "../features/agents/AgentData";
import { askForRequest } from "../features/agents/chat/requested";
import { QueryError } from "../features/agents/detail/QueryError";
import { inOneLine } from "../features/agents/history/historyText";
import { displayedState, inboxLabel } from "../features/agents/inbox";
import { stateLabel } from "../features/agents/model";
import { useAgentsUi } from "../features/agents/ui";
import { createNote } from "../features/notes/actions";
import { Interests } from "../features/pins/Interests";
import { useOptionalProjectData, useProjectList } from "../features/projects/ProjectData";
import { linkName } from "../features/terminal/linkName";
import { openNewTerminal } from "../features/terminal/newTerminal";
import { useSessions } from "../features/terminal/useSessions";
import { useRpc } from "../rpc/RpcProvider";
import { relativeTime } from "../shell/relativeTime";
import { useStartSource } from "../shell/startSource";
import { useVisibleClock } from "../shell/visibility";
import { Button, Kbd } from "../ui";
import { type FirstItem, firstItems } from "./firstItems";
import { goSection } from "./history";
import { sourceOfEmpty } from "./menus";
import { openTarget } from "./open";
import { usePane } from "./pane";
import { targetKey } from "./target";
import s from "./workbench.module.css";

const WAITING_SHOWN = 5;

function Items({
  title,
  items,
  projects,
  now,
  more,
}: {
  title: string;
  items: FirstItem[];
  projects: Parameters<typeof linkName>[0];
  now: number;
  more?: ReactNode;
}) {
  const id = useId();
  if (!items.length) return null;
  return (
    <section className={s.group} aria-labelledby={id}>
      <h2 id={id}>{title}</h2>
      <ul>
        {items.map(({ target, atMs, task, session }) => {
          const name = task ? inOneLine(task.title || "에이전트 작업") : session?.title || "터미널";
          const project = session?.projectId ? linkName(projects, session.projectId) : undefined;
          const Icon = target.kind === "agent" ? Bot : SquareTerminal;
          return (
            <li key={targetKey(target)}>
              <button
                type="button"
                className={s.row}
                onClick={() => {
                  const position = task?.inbox?.request ?? task?.attention?.request;
                  if (openTarget(target) && task && position != null) askForRequest(task.id, position);
                }}
              >
                <span className={s.icon} aria-hidden="true">
                  <Icon size={14} />
                </span>
                <span className={s.title}>{name}</span> {project && <span>{project}</span>}{" "}
                {task && <span>{inboxLabel(task) ?? stateLabel(displayedState(task), task.firstInstruction)}</span>}{" "}
                {!task?.inbox?.untilMs && <span>{relativeTime(atMs, now)}</span>}
              </button>
            </li>
          );
        })}
      </ul>
      {more}
    </section>
  );
}

/** What an empty pane and a body with no tab show: how to start, and what is waiting. `id` is the empty pane's. */
export function FirstScreen({ id }: { id?: string }) {
  const { active, focusRequest, holdsFocus } = usePane();
  // A pane split off another one hands on the folder that one was in.
  useStartSource("page", active && id ? sourceOfEmpty(id) : undefined);
  const first = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (focusRequest && holdsFocus()) first.current?.focus({ preventScroll: true });
  }, [focusRequest, holdsFocus]);
  const client = useRpc();
  const agents = useAgentData();
  const shells = useSessions({ poll: false });
  const { waiting, results, failed, snoozed, recent } = firstItems(agents.tasks, shells.items);
  const shown = waiting.slice(0, WAITING_SHOWN);
  const shared = useOptionalProjectData();
  const own = useProjectList(!shared && recent.some((item) => !!item.session));
  const now = useVisibleClock(60_000);
  const rows = { projects: shared ?? own, now };

  return (
    <div className={s.first}>
      <div className={s.starts}>
        <Button ref={first} variant="primary" onClick={() => useAgentsUi.getState().setCreating(true)}>
          새 에이전트 작업 <Kbd keys={["Ctrl", "Shift", "N"]} />
        </Button>
        <Button onClick={() => void openNewTerminal()}>
          새 터미널 <Kbd keys={["Ctrl", "Shift", "T"]} />
        </Button>
        <Button onClick={() => void createNote(client)}>새 노트</Button>
      </div>
      <QueryError query={agents.list} />
      <Items
        {...rows}
        title="답할 일"
        items={shown}
        more={
          waiting.length > WAITING_SHOWN && (
            <Button size="sm" variant="ghost" onClick={() => goSection("/agents")}>
              에이전트 목록 보기
            </Button>
          )
        }
      />
      <Items
        {...rows}
        title="새 결과"
        items={results.slice(0, WAITING_SHOWN)}
        more={
          results.length > WAITING_SHOWN && (
            <Button size="sm" variant="ghost" onClick={() => goSection("/agents")}>
              결과 더 보기
            </Button>
          )
        }
      />
      <Items
        {...rows}
        title="실패"
        items={failed.slice(0, WAITING_SHOWN)}
        more={
          failed.length > WAITING_SHOWN && (
            <Button size="sm" variant="ghost" onClick={() => goSection("/agents")}>
              실패 더 보기
            </Button>
          )
        }
      />
      <Items
        {...rows}
        title="미룬 작업"
        items={snoozed.slice(0, WAITING_SHOWN)}
        more={
          snoozed.length > WAITING_SHOWN && (
            <Button size="sm" variant="ghost" onClick={() => goSection("/agents")}>
              미룬 작업 더 보기
            </Button>
          )
        }
      />
      <Interests />
      <QueryError query={shells} />
      <Items {...rows} title="최근 작업" items={recent} />
      <p className={s.hint}>왼쪽 목록에서 고른 것도 여기에 열립니다.</p>
    </div>
  );
}
