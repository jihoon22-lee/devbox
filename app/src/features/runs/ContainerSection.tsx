import type { ContainerInfo, ContainersResult } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { Banner, Button, Menu, StatusDot } from "../../ui";
import { DataTable } from "../../ui/DataTable";
import { openItems, rowOpener } from "../../workbench/menus";
import type { Scope } from "../projects/store";
import {
  containerActions,
  containerFilterState,
  containerStateLabel,
  type DockerState,
  dockerState,
  dockerText,
  hostPorts,
} from "./dockerText";
import { useLastRead, useReadError } from "./lastRead";
import type { OwnerProject } from "./overview";
import s from "./RunsPage.module.css";
import { type RunFilter, useFoldedGroups, useOpenedGroups } from "./runFilterStore";
import { clockText } from "./runPresentation";

export interface ContainersRead {
  /** The last listing Docker gave. Absent while it never gave one. */
  data?: ContainersResult;
  /** How the last read ended. Absent until one has. */
  state?: DockerState;
  readMs?: number;
  retry(): void;
}

/** The containers, read every 5 seconds, with the rows of the last read that worked. */
export function useContainers(enabled: boolean): ContainersRead {
  // Stale at once: a list shown again reads now, not after an interval.
  const query = useRpcQuery("runtime.containers", {}, { enabled, refetchInterval: 5000, staleTime: 0 });
  const error = useReadError(query);
  const last = useLastRead("containers", query.data?.available ? query.data : undefined, query.dataUpdatedAt);
  return {
    ...last,
    state: error || query.data ? dockerState(query.data, error) : undefined,
    retry: () => void query.refetch(),
  };
}

export interface ContainerRows {
  /** The containers of the scope, before the name and state filters. */
  scoped: ContainerInfo[];
  primary: ContainerInfo[];
  /** Those outside the current project, folded away. */
  others: ContainerInfo[];
  /** [미연결] without the project list: which containers have no project is not known. */
  unknown: boolean;
}

export function containerView(
  data: ContainersResult | undefined,
  scope: Scope,
  text: string,
  state: RunFilter["state"],
): ContainerRows {
  const items = data?.items ?? [];
  const unverified = !!data?.projectsUnavailable;
  const unknown = unverified && scope.kind === "unlinked";
  const needle = text.trim().toLowerCase();
  const matches = (item: ContainerInfo) =>
    (!needle || [item.name, item.composeProject ?? ""].some((name) => name.toLowerCase().includes(needle))) &&
    (!state || containerFilterState(item) === state);
  const mine = (item: ContainerInfo) =>
    unverified || scope.kind === "all"
      ? true
      : scope.kind === "project"
        ? item.projectId === scope.id
        : !item.projectId;
  const scoped = unknown ? [] : items.filter(mine);
  const others = scope.kind === "project" && !unverified ? items.filter((item) => !mine(item)) : [];
  return { scoped, primary: scoped.filter(matches), others: others.filter(matches), unknown };
}

type RowProps = {
  /** Set where a row names its project. */
  projects?: readonly OwnerProject[];
  /** The container of the active pane. */
  activeId?: string;
  busy: boolean;
  onAction: (action: "start" | "stop" | "restart", container: ContainerInfo) => void;
};

const byName = (a: ContainerInfo, b: ContainerInfo) => a.name.localeCompare(b.name);

/**
 * One group for each Compose project and one for the rest. With a project as scope, the containers
 * outside it stay reachable in a folded list.
 */
export function ContainerSection({
  read: { data, state, readMs, retry },
  view,
  scope,
  filtered,
  projects,
  ...row
}: {
  read: ContainersRead;
  view: ContainerRows;
  scope: Scope;
  /** A name or state filter is set: what is missing may only be hidden. */
  filtered: boolean;
  projects: readonly OwnerProject[];
} & Omit<RowProps, "projects">) {
  if (!state) return null;
  const failed = state !== "read";
  const { primary, others, unknown } = view;
  if (!failed && !unknown && !primary.length && !others.length && (filtered || scope.kind === "unlinked")) return null;
  const rows = { ...row, projects: scope.kind === "all" ? projects : undefined };
  const unverified = !!data?.projectsUnavailable;
  const names = [...new Set(primary.flatMap((item) => item.composeProject ?? []))].sort((a, b) => a.localeCompare(b));
  const alone = primary.filter((item) => !item.composeProject).sort(byName);
  return (
    <section aria-label="컨테이너">
      <h3>컨테이너 {data && !unknown && (!failed || primary.length > 0) && <small>{primary.length}</small>}</h3>
      {state !== "read" && (
        <Banner
          tone="info"
          actions={
            (state === "tooSlow" || state === "unreadable") && (
              <Button size="sm" onClick={retry}>
                다시 시도
              </Button>
            )
          }
        >
          <div>{dockerText[state].title}</div>
          {dockerText[state].action && <div>{dockerText[state].action}</div>}
          {!!data?.items.length && readMs !== undefined && <div>{clockText(readMs)}에 읽은 목록입니다.</div>}
        </Banner>
      )}
      {unknown ? (
        <p className={s.muted}>프로젝트 목록을 읽지 못해 어느 컨테이너가 미연결인지 알 수 없습니다.</p>
      ) : (
        unverified && <p className={s.muted}>프로젝트 목록을 읽지 못해 컨테이너를 모두 함께 표시합니다.</p>
      )}
      {data && !unknown && !failed && !filtered && !primary.length && (
        <p className={s.muted}>{others.length ? "현재 프로젝트의 컨테이너 없음" : "컨테이너 없음"}</p>
      )}
      {unverified ? (
        primary.length > 0 && (
          <Group id="unverified" title={`소속 확인 불가 ${primary.length}개`}>
            <ContainerTable label="소속 확인 불가 컨테이너 목록" rows={[...primary].sort(byName)} {...rows} />
          </Group>
        )
      ) : (
        <>
          {names.map((name) => {
            const whole = view.scoped.filter((item) => item.composeProject === name);
            const running = whole.filter((item) => item.state === "running").length;
            return (
              <Group key={name} id={`compose:${name}`} title={name} note={`${whole.length}개 중 ${running}개 실행 중`}>
                <ContainerTable
                  label={`${name} 컨테이너 목록`}
                  rows={primary.filter((item) => item.composeProject === name).sort(byName)}
                  {...rows}
                />
              </Group>
            );
          })}
          {alone.length > 0 && (
            <>
              <h4>단독 컨테이너</h4>
              <ContainerTable label="단독 컨테이너 목록" rows={alone} {...rows} />
            </>
          )}
        </>
      )}
      {others.length > 0 && (
        <OtherContainers count={others.length}>
          <ContainerTable label="다른 컨테이너 목록" rows={[...others].sort(byName)} {...rows} />
        </OtherContainers>
      )}
    </section>
  );
}

/** Folded until the user opens it, and open then in every scope. */
function OtherContainers({ count, children }: { count: number; children: React.ReactNode }) {
  const open = useOpenedGroups((state) => state.keys.has("others"));
  const toggle = useOpenedGroups((state) => state.toggle);
  return (
    <details className={s.otherContainers} open={open}>
      <summary
        onClick={(event) => {
          event.preventDefault();
          toggle("others");
        }}
      >
        다른 컨테이너 {count}개
      </summary>
      {children}
    </details>
  );
}

/** Open until the user folds it, and folded then in every scope. */
function Group({ id, title, note, children }: { id: string; title: string; note?: string; children: React.ReactNode }) {
  const folded = useFoldedGroups((state) => state.keys.has(id));
  const toggle = useFoldedGroups((state) => state.toggle);
  return (
    <details className={s.containerGroup} open={!folded}>
      <summary
        onClick={(event) => {
          event.preventDefault();
          toggle(id);
        }}
      >
        <span>{title}</span> {note && <small>{note}</small>}
      </summary>
      {children}
    </details>
  );
}

function ContainerTable({
  label,
  rows,
  projects,
  activeId,
  busy,
  onAction,
}: { label: string; rows: ContainerInfo[] } & RowProps) {
  return (
    <DataTable
      label={label}
      rows={rows}
      rowKey={(row) => row.id}
      rowProps={(row) =>
        row.state === "paused" ? { title: "다시 이으려면 터미널에서 docker unpause를 실행하세요." } : {}
      }
      columns={[
        {
          key: "name",
          title: "이름 · 상태",
          render: (row) => {
            const project = projects?.find((item) => item.id === row.projectId)?.name ?? row.projectId;
            const word = containerStateLabel(row.state);
            return (
              <div className={s.rowSummary}>
                <Button
                  variant="ghost"
                  size="sm"
                  aria-label={`${row.name} 로그`}
                  aria-pressed={activeId === row.id}
                  {...rowOpener({ kind: "container", id: row.id })}
                >
                  <StatusDot tone={tone(row)} label={word} />
                  <span className={s.runName}>{row.name}</span>
                </Button>
                <span>
                  {[word, row.status, row.image, hostPorts(row.ports), projects && project].filter(Boolean).join(" · ")}
                </span>
              </div>
            );
          },
        },
        {
          key: "actions",
          title: "동작",
          render: (row) => {
            const can = containerActions(row.state);
            return (
              <div key={row.state} className={s.actions}>
                <Button
                  size="sm"
                  disabled={busy || !can.start}
                  onClick={() => onAction("start", row)}
                  aria-label={`${row.name} 시작`}
                >
                  시작
                </Button>
                <Button
                  size="sm"
                  disabled={busy || !can.stop}
                  onClick={() => onAction("stop", row)}
                  aria-label={`${row.name} 중지`}
                >
                  중지
                </Button>
                <Button
                  size="sm"
                  disabled={busy || !can.restart}
                  onClick={() => onAction("restart", row)}
                  aria-label={`${row.name} 재시작`}
                >
                  재시작
                </Button>
                <Menu
                  trigger={
                    <Button size="sm" variant="ghost" aria-label={`${row.name} 더 보기`}>
                      더 보기
                    </Button>
                  }
                  items={openItems({ kind: "container", id: row.id })}
                />
              </div>
            );
          },
        },
      ]}
    />
  );
}

function tone(row: ContainerInfo): "ok" | "progress" | "warn" | "danger" | "idle" {
  if (row.state === "running") return "ok";
  if (row.state === "restarting") return "progress";
  if (row.state === "paused") return "warn";
  return containerFilterState(row) === "failed" ? "danger" : "idle";
}
