import type { OverviewRow, PortInfo, Run, RunOwner, UnavailableOwner, UnavailableReason } from "../../rpc/gen/rpc";
import { messageFor } from "../../rpc/messages";
import { shortFolder } from "../../shell/homePath";
import { projectOf } from "./owner";
import type { PinOwner } from "./pinnedSources";
import { clockText, dayText, liveRun, resultLabel, runStateLabel, scheduleResultText } from "./runPresentation";

export const ownerKey = (owner: RunOwner): PinOwner => (owner.kind === "project" ? `project:${owner.id}` : owner.kind);

/** A row of a definition is that definition; without one it is its run. */
export const rowKey = (row: OverviewRow): string =>
  row.definition.state !== "known" && row.run
    ? `run/${row.run.run.id}`
    : `${ownerKey(row.owner)}/${row.group}/${row.id}`;

export const shortId = (id: string) => id.slice(0, 8);

export const processLabel = (run: Run) => (run.pid == null ? `실행 ID ${run.id}` : `PID ${run.pid}`);

/** What the active pane shows, so that its row can be marked. */
export interface ActiveRow {
  runId?: string;
  /** The project and definition of that run. */
  projectId?: string;
  defId?: string;
  containerId?: string;
}

export interface OwnerProject {
  id: string;
  name: string;
  path: string;
}

export function projectLabel(
  project: OwnerProject,
  projects: readonly OwnerProject[],
  home?: string,
  alwaysPath = false,
) {
  return alwaysPath ||
    project.name === "개인" ||
    projects.some((other) => other.id !== project.id && other.name === project.name)
    ? `${project.name}(${shortFolder(project.path, home)})`
    : project.name;
}

export interface RowName {
  /** How its buttons call it. */
  label: string;
  /** Another row of the same list has this definition ID. */
  repeated: boolean;
}

/** What a list calls an owner: a project by its name, or by its ID while the name is not known. */
export function ownerName(owner: RunOwner, projects: readonly OwnerProject[]): string {
  if (owner.kind === "personal") return "개인";
  return projects.find((project) => project.id === owner.id)?.name ?? owner.id;
}

/** Names that tell the rows of one list apart: the ID, then the owner, its folder or the process. */
export function rowNames(
  rows: readonly OverviewRow[],
  projects: readonly OwnerProject[],
  home?: string,
): Map<string, RowName> {
  const byOwner = new Map(projects.map((project) => [project.id, project]));
  const byId = new Map<string, OverviewRow[]>();
  for (const row of rows) {
    const same = byId.get(row.id);
    if (same) same.push(row);
    else byId.set(row.id, [row]);
  }
  const names = new Map<string, RowName>();
  for (const same of byId.values())
    for (const row of same) {
      let label = row.id;
      const project = byOwner.get(projectOf(row.owner) ?? "");
      const name = project ? projectLabel(project, projects, home) : ownerName(row.owner, projects);
      if (same.some((other) => ownerKey(other.owner) !== ownerKey(row.owner)) || (project && name !== project.name))
        label += ` · ${name}`;
      if (row.run && same.filter((other) => ownerKey(other.owner) === ownerKey(row.owner)).length > 1)
        label += ` ${processLabel(row.run.run)}`;
      names.set(rowKey(row), { label, repeated: same.length > 1 });
    }
  return names;
}

/** The ports seen for a live run; a Windows run says its own once it is ready. */
function portText(run: Run, ports: readonly PortInfo[]): string | undefined {
  const seen = run.windows
    ? run.ready && run.port != null
      ? [run.port]
      : []
    : ports.filter((port) => port.runId === run.id).map((port) => port.port);
  const all = [...new Set(seen)].sort((a, b) => a - b);
  if (!all.length) return;
  const more = all.length > 3 ? ` 외 ${all.length - 3}개` : "";
  return `포트 ${all.slice(0, 3).join(", ")}${more}`;
}

function sourceText(row: OverviewRow): string {
  const run = row.run?.run;
  if (row.definition.state === "known") return row.definition.source === "projectFile" ? "프로젝트 파일" : "이 PC";
  if (row.definition.state === "unknown") return "정의 확인 불가";
  if (run?.kind === "agentTest") return "에이전트 테스트";
  return run ? `정의 없음 · ${processLabel(run)}` : "정의 없음";
}

function stateText(run: Run | undefined): string {
  if (!run || !liveRun(run)) return resultLabel(run);
  const state = runStateLabel[run.state];
  return run.kind === "service" && run.state === "running" ? `${state} · ${run.ready ? "준비됨" : "준비 중"}` : state;
}

/** The second line of a row that has runs of its own. */
export function runLine(
  row: OverviewRow,
  { owner, ports, repeated, place }: { owner?: string; ports: readonly PortInfo[]; repeated: boolean; place?: string },
): string {
  const run = row.run?.run;
  return [
    owner,
    sourceText(row),
    stateText(run),
    run && liveRun(run) ? portText(run, ports) : undefined,
    `재시작 ${run?.restarts ?? 0}회`,
    ...(repeated && run ? [place, `실행 ${shortId(run.id)}`] : []),
  ]
    .filter(Boolean)
    .join(" · ");
}

/** The next time a schedule's line gives: none when its project could not be read. */
export const shownNext = (row: OverviewRow, reason?: UnavailableReason["kind"]) =>
  reason && reason !== "notReached" ? undefined : row.schedule?.nextMs;

/** The second line of a schedule; `reason` is why its project could not be read. */
export function scheduleLine(row: OverviewRow, owner?: string, reason?: UnavailableReason["kind"]): string {
  const schedule = row.schedule!;
  const result = schedule.last?.result;
  const last = [
    result ? `최근 ${scheduleResultText(result, row.owner)}` : "최근 없음",
    result === "unknown" && "저절로 다시 실행하지 않습니다.",
  ]
    .filter(Boolean)
    .join(" · ");
  const head = [owner, sourceText(row), `작업 ${schedule.task}`];
  // Only a personal schedule says whether it is used.
  if (schedule.consent === "off") return [...head, "사용 안 함"].filter(Boolean).join(" · ");
  if (schedule.consent === "unavailable")
    return [...head, "확인한 폴더가 다시 열리면 자동으로 실행", last].filter(Boolean).join(" · ");
  if (schedule.consent === "changed") return [...head, "내용이 바뀌어 실행하지 않음", last].filter(Boolean).join(" · ");
  const next = shownNext(row, reason);
  // The scheduler has no deadline on the folder: a slow one still runs when it answers.
  const tail =
    reason === "timeout"
      ? [last, "프로젝트 폴더가 답하지 않아 다음 실행을 확인하지 못했습니다."]
      : reason && reason !== "notReached"
        ? [last, "프로젝트를 읽지 못해 예약을 실행하지 않습니다."]
        : [next === undefined ? "다음 없음" : `다음 ${dayText(next, schedule.cron)}`, last];
  return [...head, ...tail].filter(Boolean).join(" · ");
}

function reasonText(reason: UnavailableReason): string {
  switch (reason.kind) {
    case "folder":
      return "프로젝트 폴더를 열 수 없습니다.";
    case "config":
      return ".devbox/devbox.toml을 읽을 수 없습니다.";
    case "definition": {
      const next = messageFor("runtime.def_invalid", { id: reason.id, reason: reason.reason }).action;
      return `‘${reason.id}’ 정의가 올바르지 않습니다. ${next}`;
    }
    case "timeout":
      return "폴더가 제때 답하지 않았습니다.";
    case "failed":
      return "실행 설정을 읽지 못했습니다.";
    case "notReached":
      return "아직 읽지 못했습니다.";
  }
}

export function unreadText({ owner, reason, lastReadMs }: UnavailableOwner, name?: string): string {
  const shown = lastReadMs === undefined ? "실행 중인 것만 보입니다." : `${clockText(lastReadMs)}에 읽은 목록입니다.`;
  return `${name ?? projectOf(owner) ?? "개인"}: ${reasonText(reason)} ${shown}`;
}
