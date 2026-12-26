import { decodeFrame } from "../../rpc/frame";
import type {
  ContainerInfo,
  ContainerUnavailableReason,
  Definition,
  DefinitionList,
  Overview,
  OverviewQuery,
  OverviewRow,
  Run,
  RunOwner,
  RunsQuery,
  RunsResult,
  ScheduleStatus,
  Suggestion,
  UnavailableOwner,
  UnitsResult,
} from "../../rpc/gen/rpc";
import { ProjectWire } from "../projects/test-wire";
export const serviceDefinition: Definition = {
  source: "thisPc",
  def: {
    kind: "service",
    id: "web",
    command: "python3 -m http.server $DEVBOX_PORT",
    cwd: null,
    env: {},
    target: "linux",
    dependsOn: [],
    worktree: null,
    secrets: [],
    restart: "no",
    restartSec: 1,
    startLimit: { burst: 3, intervalSec: 60 },
    portsHint: [],
    readyTimeoutSec: 10,
  },
};
export const runFixture: Run = {
  id: "run-1",
  projectId: "p",
  defId: "web",
  kind: "service",
  state: "running",
  exit: null,
  startedMs: 1,
  endedMs: null,
  restarts: 0,
  unit: "owned.service",
  ready: true,
  pid: 111,
  port: 8123,
  attemptId: "attempt-1",
};
const live = (run: Run) => ["starting", "running", "restarting"].includes(run.state);

export class RunWire extends ProjectWire {
  rev = "1";
  /** The definitions of the project. */
  defs = [serviceDefinition];
  /** The personal definitions. A run is personal when it has no project. */
  personal: Definition[] = [];
  shadowed: Definition[] = [];
  runs: Run[] = [{ ...runFixture }];
  selected: Run = { ...runFixture };
  /** Runs that `runtime.get` answers by their ID; any other ID gets `selected`. */
  records: Record<string, Run> = {};
  cwd?: string;
  /** `logs.open` waits for the test to answer it. */
  holdLogs = false;
  /** What `runtime.runs` returns, newest first; `defId` narrows it, `cursor` pages it. */
  history: Run[] = [];
  schedules: ScheduleStatus[] = [];
  /** Set to say that Docker cannot be asked. */
  dockerMissing?: ContainerUnavailableReason;
  historyFails = false;
  /** `runtime.containers` fails with this code. */
  containersError?: string;
  units: UnitsResult = { available: true, items: [], projectsUnavailable: false, truncated: false };
  /** `observe.units` fails with this code. */
  unitsError?: string;
  trust: DefinitionList["trust"] = "not_required";
  suggestions: Suggestion[] = [];
  projectsUnavailable = false;
  /** `runtime.overview` waits for the test to answer it. */
  holdOverview = false;
  unavailable: UnavailableOwner[] = [];
  readMs = 1;
  /** `runtime.list` gets no answer. */
  holdList = false;
  /** The overview's rows instead of those made from `defs` and `runs`. */
  rows?: OverviewRow[];
  /** `observe.port_list` waits for the test to answer it. */
  holdPorts = false;
  /** The listening ports instead of the one of `run-1`. */
  ports?: { port: number; runId: string }[];
  /** Answers `projects.list` by itself. */
  projects?: { id: string; name: string; path: string; favorite: boolean; addedMs: number }[];
  containers: ContainerInfo[] = [
    {
      id: "a".repeat(64),
      name: "owned-container",
      image: "fake",
      state: "running",
      status: "Up",
      ports: "",
      projectId: "p",
    },
  ];
  override send(frame: Uint8Array) {
    super.send(frame);
    const request = JSON.parse(new TextDecoder().decode(decodeFrame(frame).body));
    let result: unknown;
    switch (request.method) {
      case "runtime.overview":
        if (this.holdOverview) return;
        result = this.overview(request.params);
        break;
      case "projects.list":
        if (!this.projects) return;
        result = { rev: this.rev, items: this.projects };
        break;
      case "runtime.list": {
        if (this.holdList) return;
        const personal = request.params.owner?.kind === "personal";
        result = {
          rev: this.rev,
          defs: personal ? this.personal : this.defs,
          shadowed: personal ? [] : this.shadowed,
          runs: this.runs.filter((run) => (run.projectId === null) === personal),
          trust: personal ? "not_required" : this.trust,
          nextCursor: null,
        };
        break;
      }
      case "runtime.detect":
        result = this.suggestions;
        break;
      case "runtime.get":
        result = { rev: this.rev, run: this.records[request.params.runId] ?? this.selected, cwd: this.cwd };
        break;
      case "runtime.runs":
        if (this.historyFails) {
          queueMicrotask(() => this.deliver({ type: "response", id: request.id, error: { code: "internal" } }));
          return;
        }
        result = this.page(request.params);
        break;
      case "observe.units":
        if (this.unitsError) {
          const error = { code: this.unitsError };
          queueMicrotask(() => this.deliver({ type: "response", id: request.id, error }));
          return;
        }
        result = this.units;
        break;
      case "runtime.containers":
        if (this.containersError) {
          const error = { code: this.containersError };
          queueMicrotask(() => this.deliver({ type: "response", id: request.id, error }));
          return;
        }
        result = this.dockerMissing
          ? { available: false, reason: this.dockerMissing, items: [], projectsUnavailable: false }
          : { available: true, items: this.containers, projectsUnavailable: this.projectsUnavailable };
        break;
      case "runtime.schedules":
        result = { items: this.schedules };
        break;
      case "observe.port_list": {
        if (this.holdPorts) return;
        const items = this.ports?.map((port) => ({ ...port, proto: "tcp", addr: "127.0.0.1" })) ?? [
          {
            port: 8123,
            proto: "tcp",
            addr: "127.0.0.1",
            pid: 111,
            process: "owned",
            startTimeMs: 1,
            runId: "run-1",
            containerId: null,
            projectId: "p",
          },
        ];
        result = { items, projectsUnavailable: false, containers: { state: "read", readMs: 1 } };
        break;
      }
      case "observe.processes":
        result = [
          {
            pid: 111,
            name: "owned",
            uid: 1000,
            cwd: "/owned",
            startTimeMs: 1,
            cpuPercent: 1.5,
            rssBytes: 1048576,
            unit: "owned.service",
            runId: "run-1",
            projectId: "p",
          },
        ];
        break;
      case "logs.open":
        if (this.holdLogs) return;
        result = { streamId: 100 + this.requests("logs.open").length };
        break;
      default:
        return;
    }
    queueMicrotask(() => this.deliver({ type: "response", id: request.id, result }));
  }
  /** The daemon's keyset page: only a call with a cursor gets one back. */
  page({ defId, limit, cursor }: RunsQuery): RunsResult {
    let rows = this.history.filter((run) => !defId || run.defId === defId);
    if (cursor?.at === "after")
      rows = rows.filter(
        (run) => run.startedMs < cursor.startedMs || (run.startedMs === cursor.startedMs && run.id < cursor.id),
      );
    const items = rows.slice(0, limit);
    const last = items.at(-1);
    return cursor && last && rows.length > items.length
      ? {
          rev: this.rev,
          items,
          nextCursor: { at: "after", startedMs: last.startedMs, id: last.id, filter: defId ?? "" },
        }
      : { rev: this.rev, items };
  }
  /** The rows of one owner's definitions and of its runs without one. */
  private rowsOf(owner: RunOwner, defs: Definition[], runs: Run[]): OverviewRow[] {
    const view = (run: Run) => ({ run });
    const personal = owner.kind === "personal";
    const needsApproval = (row: Definition, seen = new Set<string>()): boolean => {
      if (personal || this.trust !== "approval_required" || seen.has(row.def.id)) return false;
      seen.add(row.def.id);
      if (row.source === "projectFile") return true;
      const ids = row.def.kind === "schedule" ? [row.def.task] : row.def.dependsOn;
      return ids.some((id) => {
        const next = defs.find((d) => d.def.id === id);
        return !!next && needsApproval(next, seen);
      });
    };
    const rows: OverviewRow[] = defs.map((row) => {
      const base = {
        owner,
        group: row.def.kind,
        id: row.def.id,
        definition: { state: "known" as const, source: row.source, needsApproval: needsApproval(row) },
      };
      if (row.def.kind === "schedule") {
        const status = this.schedules.find((item) => item.id === row.def.id);
        const schedule = {
          task: row.def.task,
          cron: row.def.cron,
          ...(status?.next ? { nextMs: Date.parse(status.next) } : {}),
          ...(status?.last ? { last: { atMs: Date.parse(status.last.at), result: status.last.result } } : {}),
          ...(personal ? { consent: status?.consent ?? ("off" as const) } : {}),
        };
        return { ...base, others: [], otherCount: 0, schedule };
      }
      const mine = runs.filter((run) => run.defId === row.def.id);
      const [first, ...rest] = mine.filter(live);
      const run = first ?? mine[0];
      return { ...base, ...(run ? { run: view(run) } : {}), others: rest.map(view), otherCount: rest.length };
    });
    for (const run of runs)
      if (!defs.some((row) => row.def.id === run.defId))
        rows.push({
          owner,
          group: "noDefinition",
          id: run.defId,
          definition: { state: "gone" },
          run: view(run),
          others: [],
          otherCount: 0,
        });
    return rows;
  }
  /** What the daemon builds from the same definitions and runs: personal, and the project `p` or the scope's. */
  overview(query: OverviewQuery): Overview {
    const project = { kind: "project" as const, id: query.scope.kind === "project" ? query.scope.id : "p" };
    const rows = this.rows ?? [
      ...this.rowsOf(
        { kind: "personal" },
        this.personal,
        this.runs.filter((run) => run.projectId === null),
      ),
      ...this.rowsOf(
        project,
        this.defs,
        this.runs.filter((run) => run.projectId !== null),
      ),
    ];
    const order = ["service", "task", "schedule", "noDefinition"];
    const text = query.text?.toLowerCase();
    return {
      rev: this.rev,
      readMs: this.readMs,
      unavailable: this.unavailable,
      rows: rows
        .filter(
          (row) => query.scope.kind === "all" || (row.owner.kind === "personal") === (query.scope.kind === "unlinked"),
        )
        .filter((row) => !text || row.id.toLowerCase().includes(text))
        .filter((row) => !query.kinds.length || query.kinds.includes(row.group))
        .filter((row) => !query.states.length || query.states.includes(row.run && live(row.run.run) ? "live" : "other"))
        .sort((a, b) => order.indexOf(a.group) - order.indexOf(b.group)),
    };
  }
  changed(rev: string) {
    this.rev = rev;
    const subscription = this.sent.find(
      (message) => message.type === "subscribe" && message.topic === "runtime.changed",
    );
    if (!subscription) throw new Error("missing runtime topic subscription");
    this.deliver({ type: "event", subId: subscription.id, rev, payload: { rev, projectId: "p" } });
  }
  reject(method: string, code: string, diagnosticId?: string) {
    this.deliver({
      type: "response",
      id: this.request(method, -1).id,
      error: { code, detail: { id: "p" } },
      ...(diagnosticId ? { diagnosticId } : {}),
    });
  }
}
