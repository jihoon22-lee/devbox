import type {
  AgentTask,
  EvidenceValidity,
  MissedPolicy,
  RestartPolicy,
  Run,
  RunDef,
  RunFolder,
  RunOwner,
  RunState,
  ScheduleOutcome,
} from "../../rpc/gen/rpc";
import { shortFolder } from "../../shell/homePath";
export const liveRun = (run?: Run) => !!run && ["starting", "running", "restarting"].includes(run.state);
export const runStateLabel: Record<RunState, string> = {
  starting: "시작 중",
  running: "실행 중",
  restarting: "재시작 중",
  exited: "종료",
  failed: "실패",
  stopped: "중지됨",
};
export function resultLabel(run?: Run) {
  if (!run) return "실행 기록 없음";
  if (run.state === "exited" && run.exit?.code === 0) return "완료 · 종료 코드 0";
  if (run.exit?.code != null) return `종료 코드 ${run.exit.code}`;
  if (run.exit?.signal) return `신호 ${run.exit.signal}`;
  return runStateLabel[run.state];
}
/** A run that has ended in failure: its state says so, or it exited with a code other than 0. */
export function failedRun(run: Run): boolean {
  return !liveRun(run) && (run.state === "failed" || (run.exit?.code != null && run.exit.code !== 0));
}
export function runTone(run?: Run): "idle" | "progress" | "ok" | "danger" {
  if (!run) return "idle";
  if (liveRun(run)) return run.ready ? "ok" : "progress";
  if (run.state === "exited" && run.exit?.code === 0) return "ok";
  return failedRun(run) ? "danger" : "idle";
}

const scheduleResultLabel: Record<ScheduleOutcome, string> = {
  claimed: "시작 준비",
  running: "실행 중",
  succeeded: "성공",
  failed: "실패",
  stopped: "중지됨",
  skippedMissed: "지난 예약 건너뜀",
  skippedTrust: "승인 필요로 건너뜀",
  unknown: "실행 여부를 알 수 없음",
};
/** Personal work has nothing to approve: its schedule stops when what it runs changes. */
export function scheduleResultText(result: ScheduleOutcome, owner: RunOwner): string {
  return result === "skippedTrust" && owner.kind === "personal" ? "내용이 바뀌어 건너뜀" : scheduleResultLabel[result];
}
export const kindLabel: Record<RunDef["kind"], string> = { task: "작업", service: "서비스", schedule: "예약" };
export const missedLabel: Record<MissedPolicy, string> = { skip: "건너뛰기", runOnce: "한 번 실행" };
export const restartLabel: Record<RestartPolicy, string> = {
  no: "재시작 안 함",
  onFailure: "실패하면 재시작",
  always: "항상 재시작",
};
/** The folder a run started in, in words. Undefined when it is not known. */
export function runPlace(
  folder: RunFolder | undefined,
  tasks: readonly AgentTask[],
  home?: string,
): string | undefined {
  if (!folder) return;
  if (folder.kind === "project") return shortFolder(folder.path, home);
  if (folder.kind === "outside") return "프로젝트 밖 폴더";
  const title = tasks.find((task) => task.id === folder.id)?.title;
  return title ? `에이전트 작업 ‘${title}’` : "에이전트 작업 폴더";
}

/** A clock time of this PC. */
export function clockText(ms: number, cron?: string): string {
  const date = new Date(ms);
  const parts = [date.getHours(), date.getMinutes()];
  if (cron?.trim().split(/\s+/).length === 6) parts.push(date.getSeconds());
  return parts.map((part) => String(part).padStart(2, "0")).join(":");
}
/** A day and a clock time of this PC. */
export function dayText(ms: number, cron?: string): string {
  const date = new Date(ms);
  return `${date.getMonth() + 1}월 ${date.getDate()}일 ${clockText(ms, cron)}`;
}

const validityLabel: Record<EvidenceValidity, string> = {
  current: "현재 코드에서 통과",
  changedAfter: "검사 후 변경",
  changedDuring: "검사 중 변경",
  unknown: "확인 불가",
};

export function checkLabel(run: Run | undefined, validity: EvidenceValidity) {
  if (!run) return "검사하지 않음";
  if (liveRun(run)) return "검사 중";
  if (failedRun(run)) return "실패";
  if (
    run.state !== "exited" ||
    run.exit?.code !== 0 ||
    run.exit.signal ||
    !run.attemptId ||
    run.attemptId !== run.exit.attemptId
  )
    return "확인 불가";
  return validityLabel[validity];
}
