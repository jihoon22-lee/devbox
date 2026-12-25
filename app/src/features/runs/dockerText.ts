import type { RpcError } from "../../rpc/client";
import type { ContainerInfo, ContainerReadState, ContainersResult, OverviewState } from "../../rpc/gen/rpc";

export type DockerState = "read" | "notInstalled" | "notAnswering" | "tooSlow" | "unreadable";

export function dockerState(result?: ContainersResult, error?: RpcError | null): DockerState {
  if (error) return error.code === "runtime.container_timeout" ? "tooSlow" : "unreadable";
  if (result && !result.available) return result.reason === "cliMissing" ? "notInstalled" : "notAnswering";
  return "read";
}

export const dockerText: Record<Exclude<DockerState, "read">, { title: string; action?: string }> = {
  notInstalled: { title: "Docker가 설치되어 있지 않습니다." },
  notAnswering: {
    title: "Docker가 답하지 않습니다.",
    action: "Docker Desktop이 켜져 있는지, 이 배포판의 WSL 연동이 켜져 있는지 확인하세요.",
  },
  tooSlow: { title: "Docker가 3초 안에 답하지 않았습니다." },
  unreadable: { title: "컨테이너를 읽지 못했습니다." },
};

/** Said where ports are shown when the containers' own ports are not among them. */
export const portsUnread: Partial<Record<ContainerReadState, string>> = {
  notAnswering: "Docker가 답하지 않아 컨테이너 포트가 빠져 있습니다.",
  tooSlow: "Docker가 3초 안에 답하지 않아 컨테이너 포트가 빠져 있습니다.",
  unreadable: "컨테이너를 읽지 못해 컨테이너 포트가 빠져 있습니다.",
};

const LABELS: Record<string, string> = {
  running: "실행 중",
  restarting: "재시작 중",
  paused: "일시중지됨",
  exited: "중지됨",
  created: "생성됨",
  dead: "문제 있음",
  removing: "지우는 중",
};

/** A word Docker may add later is shown as it came. */
export const containerStateLabel = (state: string) => LABELS[state] ?? state;

const up = (state: string) => state === "running" || state === "restarting" || state === "paused";

export const containerActions = (state: string): { start: boolean; stop: boolean; restart: boolean } => {
  const down = state === "exited" || state === "created";
  return { start: down, stop: up(state), restart: up(state) || down };
};

/** Where the state filter of the run list puts a container. */
export function containerFilterState({ state, status }: Pick<ContainerInfo, "state" | "status">): OverviewState {
  if (up(state)) return "live";
  if (state === "dead") return "failed";
  return state === "exited" && status.startsWith("Exited (") && !status.startsWith("Exited (0)") ? "failed" : "other";
}

/** The published host ports of Docker's port text, such as `0.0.0.0:8080->80/tcp, 5432/tcp`. */
export function hostPorts(ports: string): string | undefined {
  const all = [
    ...new Set(
      ports
        .split(", ")
        .filter((part) => part.includes("->"))
        .map((part) => part.slice(0, part.indexOf("->")))
        .map((host) => host.slice(host.lastIndexOf(":") + 1)),
    ),
  ];
  if (!all.length) return;
  const more = all.length > 3 ? ` 외 ${all.length - 3}개` : "";
  return `포트 ${all.slice(0, 3).join(", ")}${more}`;
}
