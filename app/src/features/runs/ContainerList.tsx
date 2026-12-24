import type { ContainerInfo, ContainersResult } from "../../rpc/gen/rpc";
import { Button, Menu, StatusDot } from "../../ui";
import { DataTable } from "../../ui/DataTable";
import { openItems, rowOpener } from "../../workbench/menus";
import s from "./RunsPage.module.css";

/** What the active pane shows, so that its row can be marked. */
export interface ActiveRow {
  runId?: string;
  /** The project and definition of that run. */
  projectId?: string;
  defId?: string;
  containerId?: string;
}
type RowProps = {
  /** The container of the active pane. */
  activeId?: string;
  busy: boolean;
  onAction: (action: "start" | "stop" | "restart", container: ContainerInfo) => void;
};
/**
 * With a project, only its containers are listed open and the rest stay reachable in a folded group.
 * Without one, every row given is in one list.
 */
export function ContainerList({
  result,
  projectId,
  ...row
}: { result?: ContainersResult; projectId?: string } & RowProps) {
  if (!result?.available) return null;
  const together = result.projectsUnavailable || projectId === undefined;
  const primary = together ? result.items : result.items.filter((item) => item.projectId === projectId);
  const others = together ? [] : result.items.filter((item) => item.projectId !== projectId);
  return (
    <section aria-label="컨테이너">
      <h3>
        컨테이너 <small>{primary.length}</small>
      </h3>
      {result.projectsUnavailable && <p>프로젝트 목록을 읽지 못해 컨테이너를 모두 함께 표시합니다.</p>}
      {primary.length === 0 ? (
        <p className={s.muted}>{others.length ? "현재 프로젝트의 컨테이너 없음" : "컨테이너 없음"}</p>
      ) : (
        <ContainerTable label="컨테이너 목록" rows={primary} {...row} />
      )}
      {others.length > 0 && (
        <details className={s.otherContainers}>
          <summary>다른 컨테이너 {others.length}개</summary>
          <ContainerTable label="다른 컨테이너 목록" rows={others} {...row} />
        </details>
      )}
    </section>
  );
}
function ContainerTable({
  label,
  rows,
  activeId,
  busy,
  onAction,
}: { label: string; rows: ContainerInfo[] } & RowProps) {
  return (
    <DataTable
      label={label}
      rows={rows}
      rowKey={(row) => row.id}
      columns={[
        {
          key: "name",
          title: "이름 · 상태",
          render: (row) => (
            <div className={s.rowSummary}>
              <Button
                variant="ghost"
                size="sm"
                aria-label={`${row.name} 로그`}
                aria-pressed={activeId === row.id}
                {...rowOpener({ kind: "container", id: row.id })}
              >
                <StatusDot tone={row.state === "running" ? "ok" : "idle"} label={row.state} />
                {row.name}
              </Button>
              <span>
                {row.status} · {row.image}
              </span>
            </div>
          ),
        },
        {
          key: "actions",
          title: "동작",
          render: (row) => (
            <div className={s.actions}>
              <Button
                size="sm"
                disabled={busy || row.state === "running"}
                onClick={() => onAction("start", row)}
                aria-label={`${row.name} 시작`}
              >
                시작
              </Button>
              <Button
                size="sm"
                disabled={busy || row.state !== "running"}
                onClick={() => onAction("stop", row)}
                aria-label={`${row.name} 중지`}
              >
                중지
              </Button>
              <Button
                size="sm"
                disabled={busy}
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
          ),
        },
      ]}
    />
  );
}
