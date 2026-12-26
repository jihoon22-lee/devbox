import type { ImportRefusal, PastReason } from "../../../rpc/gen/rpc";
import { shown } from "../chat/unseen";

const tools: Record<string, string> = {
  codex: "Codex",
  claude: "Claude Code",
  opencode: "OpenCode",
  antigravity: "Antigravity",
  pi: "Pi",
  omp: "omp",
};
export const toolName = (tool: string) =>
  Object.hasOwn(tools, tool) ? tools[tool]! : shown(tool.replace(/^registered:/, ""));

export function pastText(reason: PastReason, tool: string): string {
  return {
    open: "아직 끝내지 않은 대화입니다.",
    running: `터미널에서 ${tool}가 아직 실행 중입니다. 그 프로그램을 끝낸 뒤 이어서 하세요.`,
    command: "터미널에서 시작한 작업은 이어서 할 수 없습니다.",
    neverUsed: "지시를 받은 적이 없는 대화라 이어서 할 수 없습니다.",
    folderGone: "작업 폴더를 열 수 없거나 경로가 다른 곳을 가리킵니다. 위치를 다시 확인하세요.",
    recordGone: `${tool}에 이 대화의 기록이 없어 이어서 할 수 없습니다.`,
    tool: `${tool}는 지난 대화를 다시 열지 못합니다.`,
    unreadable: "이 버전에서 읽을 수 없는 대화입니다.",
  }[reason];
}
export function importText(reason: ImportRefusal, tool: string): string {
  return {
    changes: `${tool}는 대화를 여는 것만으로 기록이 바뀔 수 있어 가져오지 않습니다.`,
    signIn: `${tool}에 로그인하지 않았습니다. 터미널에서 로그인한 뒤 [다시 확인]을 누르세요.`,
    failed: `${tool}를 대화로 열지 못했습니다.`,
    folderSettings: "이 도구로 대화를 열 때 폴더 설정을 확인한 뒤 다시 가져오세요. 믿는 설정만 허용하세요.",
    notFound: "그 ID의 대화가 없습니다.",
    otherFolder: "다른 폴더에서 한 대화입니다. 그 폴더를 고르세요.",
  }[reason];
}
