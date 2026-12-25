import { type ReactNode, useEffect, useMemo, useRef } from "react";
import type { AgentTask, Run } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { isListCollapsed, useLayout } from "../../shell/layout";
import { Banner, Button, EmptyState, Menu, type MenuItem } from "../../ui";
import { startedHere } from "../../workbench/input";
import { findPane, retarget } from "../../workbench/layout";
import { changeOrWarn, openTarget } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import { targetKey } from "../../workbench/target";
import { useAgentSummary } from "../agents/AgentData";
import { AddProjectAction, useNoRegisteredProjects } from "../projects/AddProjectAction";
import { useOptionalProjectData, useProjectList } from "../projects/ProjectData";
import { scopeOf, useCurrentProject } from "../projects/store";
import { ContainerSection, containerView, useContainers } from "./ContainerSection";
import type { RowHandlers } from "./DefinitionRow";
import { OverviewSections } from "./OverviewSections";
import { ownerKey, projectLabel } from "./overview";
import { RunFilters } from "./RunFilters";
import s from "./RunsPage.module.css";
import { useRunFilters } from "./runFilterStore";
import { clockText } from "./runPresentation";
import { usePortList } from "./systemMetrics";
import { openSystem } from "./systemView";
import { UnitSection, unitView, useUnits } from "./UnitSection";
import { UnreadOwners } from "./UnreadOwners";
import { useAddDefinition } from "./useAddDefinition";
import { useOverview } from "./useOverview";
import { useRowMarks } from "./useRowMarks";
import { useRunActions } from "./useRunActions";

const NO_TASKS: AgentTask[] = [];

function ListHead({ items }: { items: MenuItem[] }): ReactNode {
  return (
    <header className={s.toolbar}>
      <h2>실행</h2>
      <Menu trigger={<Button size="sm">작업 추가 ▾</Button>} items={items} />
      <Button size="sm" onClick={() => openSystem()}>
        시스템 상태
      </Button>
    </header>
  );
}

/** Where a new run is shown: in the pane of the one it follows, or else in a tab of its own. */
function showRun(run: Run, previousId: string | undefined, stayed: boolean): void {
  const target = { kind: "run", id: run.id } as const;
  const earlier = previousId && targetKey({ kind: "run", id: previousId });
  if (earlier && findPane(useWorkbench.getState().layout, earlier))
    changeOrWarn((layout) => retarget(layout, earlier, target));
  // Behind in another section too: an answer that comes late does not take the user there.
  else if (stayed) openTarget(target, { place: "preview", show: "visible" });
  else openTarget(target, { show: "behind" });
}

/** What `/runs` draws: the list beside the one body. A scope changes the list alone. */
export function RunsRoute() {
  const id = useCurrentProject((state) => state.id);
  const unlinked = useCurrentProject((state) => state.unlinked);
  const scope = useMemo(() => scopeOf({ id, unlinked }), [id, unlinked]);
  const projectId = scope.kind === "project" ? scope.id : undefined;
  const filter = useRunFilters();
  const filtered = !!(filter.text || filter.state || filter.kind);
  const overview = useOverview(scope, filter);
  const collapsed = useLayout(isListCollapsed);
  // Another type's filter reads neither of them.
  const showContainers = !filter.kind || filter.kind === "container";
  const showUnits = !filter.kind || filter.kind === "unit";
  const containers = useContainers(!collapsed && showContainers);
  const units = useUnits(!collapsed && showUnits);

  const shared = useOptionalProjectData();
  // Outside the shell's provider the same list is read directly.
  const own = useProjectList(!shared);
  const projects = (shared ?? own).data?.items ?? [];
  const noProjects = useNoRegisteredProjects() && scope.kind === "all";
  const tasks = useAgentSummary()?.list.data?.items ?? NO_TASKS;
  const home = useRpcQuery("system.info", {}).data?.homeDir;
  const ports = usePortList(!collapsed).data?.items ?? [];

  const { active, revealed, unmark } = useRowMarks(scope, overview.data, overview.fetching);
  // Whether the user is still where the last start or restart was pressed.
  const stayed = useRef<() => boolean>(() => false);
  const ownerLabel = (id: string) => {
    const item = projects.find((p) => p.id === id);
    return item ? projectLabel(item, projects, home, true) : id;
  };
  const add = useAddDefinition(projectId, overview.retry, ownerLabel, home);
  const actions = useRunActions((run, previousId) => showRun(run, previousId, stayed.current()), ownerLabel, overview.data?.rows);

  // One object for the life of the list, so that a row is drawn again only when it changes.
  const latest = useRef({ actions, rows: overview.data?.rows });
  latest.current = { actions, rows: overview.data?.rows };
  const handlers = useMemo<RowHandlers>(
    () => ({
      start: (row) => {
        stayed.current = startedHere();
        // A schedule starts its task, whose row has the runs.
        const task = row.schedule?.task;
        const previous = task
          ? (latest.current.rows?.find((other) => ownerKey(other.owner) === ownerKey(row.owner) && other.id === task)
              ?.run?.run.id ?? row.schedule?.last?.runId)
          : row.run?.run.id;
        latest.current.actions.start(row.owner, task ?? row.id, previous);
      },
      stop: (run, undoable) => latest.current.actions.stop(run, undoable),
      restart: (run) => {
        stayed.current = startedHere();
        latest.current.actions.restart(run);
      },
      edit: (row) => latest.current.actions.edit(row.owner, row.id),
      review: (row) => latest.current.actions.review(row.id),
      remove: (row) => latest.current.actions.remove(row.owner, row.id, row.run?.run),
    }),
    [],
  );

  const list = useRef<HTMLDivElement>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: A new scope's list starts at its top.
  useEffect(() => {
    if (list.current) list.current.scrollTop = 0;
  }, [scope]);

  const containerRows = containerView(containers.data, scope, filter.text, filter.state);
  const unitRows = unitView(units.data, scope, filter.text, filter.state);
  // Of each kind on show: whether its read ended, whether it missed something, and how many rows it has.
  const kinds = [
    filter.kind !== "container" &&
      filter.kind !== "unit" && {
        ended: !!overview.data && !overview.error,
        missed: !!overview.data?.unavailable.length,
        count: overview.data?.rows.length ?? 0,
      },
    showContainers && {
      ended: !!containers.state,
      // Without Docker there is no container to miss.
      missed: (containers.state !== "read" && containers.state !== "notInstalled") || containerRows.unknown,
      count: containerRows.primary.length + containerRows.others.length,
    },
    showUnits && {
      ended: !!(units.data || units.error || units.unavailable),
      missed: !!(units.error || units.unavailable || units.data?.truncated) || unitRows.unknown,
      count: unitRows.rows.length,
    },
  ].filter((kind) => !!kind);
  const none = kinds.every((kind) => kind.ended && !kind.count);
  const noMatch = filtered && none;
  // Said only of what was read: Docker that is missing has its own line.
  const nothingUnlinked =
    scope.kind === "unlinked" && !filtered && none && containers.state === "read" && !kinds.some((kind) => kind.missed);

  // Personal rows need no project. While a filter is set, whether there are any is not known.
  const rowsFirst = filtered || !!overview.data?.rows.length;
  const offerProject = noProjects && (
    <EmptyState
      title="등록된 프로젝트가 없습니다"
      body="프로젝트를 추가하면 서비스와 작업이 여기에 보입니다."
      action={<AddProjectAction />}
    />
  );

  return (
    <div className={s.list} ref={list} onClickCapture={unmark}>
      <ListHead items={add.items} />
      <RunFilters clearable={!noMatch} />
      {actions.feedback}
      {overview.error &&
        (overview.data ? (
          <Banner
            tone="warn"
            actions={
              <Button size="sm" onClick={overview.retry}>
                다시 시도
              </Button>
            }
          >
            실행 목록을 다시 읽지 못했습니다. {clockText(overview.data.readMs)}에 읽은 내용입니다.
          </Banner>
        ) : (
          <Banner
            tone="danger"
            actions={
              <Button size="sm" onClick={overview.retry}>
                다시 불러오기
              </Button>
            }
          >
            실행 목록을 불러오지 못했습니다. 저장된 정의는 유지됩니다.
          </Banner>
        ))}
      <UnreadOwners unread={overview.unread} projects={projects} onRetry={overview.retry} />
      {add.suggestions}
      {overview.pending && <p role="status">실행 목록을 불러오는 중…</p>}
      {!rowsFirst && !overview.pending && offerProject}
      {noMatch && (
        <div className={s.muted}>
          <p>
            {kinds.some((kind) => kind.missed)
              ? "읽은 곳에는 조건에 맞는 항목이 없습니다."
              : "조건에 맞는 항목이 없습니다."}
          </p>
          <Button size="sm" onClick={filter.clear}>
            필터 지우기
          </Button>
        </div>
      )}
      {nothingUnlinked && (
        <div className={s.muted}>
          <p>미연결 항목이 없습니다.</p>
          <Button size="sm" onClick={add.choose}>
            작업 추가
          </Button>
        </div>
      )}
      <div className={s.listGroups}>
        {overview.data && (
          <OverviewSections
            data={overview.data}
            scope={scope}
            // Rows of the filter before can still be up while this one is read.
            filtered={filtered || overview.narrowed}
            projects={projects}
            tasks={tasks}
            home={home}
            ports={ports}
            active={active}
            revealed={revealed}
            busy={actions.busy}
            handlers={handlers}
          />
        )}
        {showContainers && (
          <ContainerSection
            read={containers}
            view={containerRows}
            scope={scope}
            filtered={!!(filter.text || filter.state)}
            projects={projects}
            activeId={active.containerId}
            busy={actions.busy}
            onAction={actions.containerAction}
          />
        )}
        {showUnits && <UnitSection read={units} view={unitRows} projects={projects} />}
      </div>
      {rowsFirst && offerProject}
      {add.dialogs}
    </div>
  );
}
