import { decodeFrame } from "../../rpc/frame";
import type {
  ContainerInfo,
  ContainerUnavailableReason,
  Definition,
  DefinitionList,
  Run,
  ScheduleStatus,
  Suggestion,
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
export class RunWire extends ProjectWire {
  rev = "1";
  defs = [serviceDefinition];
  shadowed: Definition[] = [];
  runs: Run[] = [{ ...runFixture }];
  selected: Run = { ...runFixture };
  /** Runs that `runtime.get` answers by their ID; any other ID gets `selected`. */
  records: Record<string, Run> = {};
  cwd?: string;
  /** `logs.open` waits for the test to answer it. */
  holdLogs = false;
  /** What `runtime.runs` returns: the project's latest runs of every definition. */
  history: Run[] = [];
  schedules: ScheduleStatus[] = [];
  /** Set to say that Docker cannot be asked. */
  dockerMissing?: ContainerUnavailableReason;
  historyFails = false;
  trust: DefinitionList["trust"] = "not_required";
  suggestions: Suggestion[] = [];
  projectsUnavailable = false;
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
      case "runtime.list":
        result = {
          rev: this.rev,
          defs: this.defs,
          shadowed: this.shadowed,
          runs: this.runs,
          trust: this.trust,
          nextCursor: null,
        };
        break;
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
        result = { rev: this.rev, items: this.history };
        break;
      case "runtime.containers":
        result = this.dockerMissing
          ? { available: false, reason: this.dockerMissing, items: [], projectsUnavailable: false }
          : { available: true, items: this.containers, projectsUnavailable: this.projectsUnavailable };
        break;
      case "runtime.schedules":
        result = { items: this.schedules };
        break;
      case "observe.ports":
        result = [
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
        break;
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
