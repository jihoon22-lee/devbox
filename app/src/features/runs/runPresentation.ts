import type { ContainerUnavailableReason, Run, RunState, ScheduleOutcome } from "../../rpc/gen/rpc";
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

export const scheduleResultLabel: Record<ScheduleOutcome, string> = {
  claimed: "시작 준비",
  running: "실행 중",
  succeeded: "성공",
  failed: "실패",
  stopped: "중지됨",
  skippedMissed: "지난 예약 건너뜀",
  skippedTrust: "승인 필요로 건너뜀",
};
/** Why Docker cannot be asked about containers. */
export const unavailableText = (reason?: ContainerUnavailableReason) =>
  reason === "cliMissing" ? "Docker CLI가 설치되어 있지 않습니다." : "Docker 데몬을 사용할 수 없습니다.";
