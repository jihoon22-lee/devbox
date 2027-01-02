import type {
  ChatChoice,
  ChatConversation,
  ChatFailure,
  ChatFileChange,
  ChatItemBody,
  ChatRequest,
  NoticeCode,
  OpenFailure,
  PauseReason,
  PendingState,
  SettingKey,
  ToolOption,
} from "../../../rpc/gen/rpc";
import { HANDOVER } from "../limits";
import { failureLabel } from "../model";
import type { ChatStatus } from "./chatStatus";
import { towardValue } from "./settingView";
import { toolText } from "./toolText";

export function completeAnswer(body: Extract<ChatItemBody, { kind: "answer" }>) {
  return [body.text, ...body.questions.map((asked) => asked.label || asked.name)].filter(Boolean).join("\n");
}

/** Code units of an open text that are drawn. */
export const TAIL = 64 * 1024;

/** The end of a text that still grows, from the start of a line, so that a piece costs the end only. */
export function openTail(text: string): { text: string; cut: boolean } {
  if (text.length <= TAIL) return { text, cut: false };
  let from = text.length - TAIL;
  const line = text.indexOf("\n", from - 1);
  if (line >= 0 && line + 1 < text.length) from = line + 1;
  // Not between the two halves of a character.
  else if ((text.charCodeAt(from) & 0xfc00) === 0xdc00) from++;
  return { text: text.slice(from), cut: true };
}

const counted = (value: number) => value.toLocaleString("ko-KR");
/** Only the first or the last lines of a text are there. */
export const cutText = (which: "처음" | "마지막", shown: number, rest: number) =>
  `${which} ${counted(shown)}줄만 보입니다 · 나머지 ${counted(rest)}줄`;
/** What is not there of a text. The daemon takes out the middle and a tool the end, so no place is named. */
export const leftOutText = (bytes: number) => (bytes > 0 ? `${Math.ceil(bytes / 1024)}KB를 줄였습니다` : undefined);
export const askerText = (asker: string) => `${asker}의 질문`;
export const folderText = (folder: string) => `폴더: ${folder}`;
/** An open request of which the card cannot show all. */
export const INCOMPLETE = "내용을 모두 보일 수 없어 거절만 할 수 있습니다.";
/** Over the choices of a tool the user registered. Ours stand apart from them. */
export const OWN_WORDS =
  "이 단추의 말은 도구가 정했습니다. 거절이라고 밝히지 않은 것은 계속 허용하는 것일 수 있습니다.";

/** `next`: what to do about it. `text`: the tool's own words. */
type Words = { title: string; next?: string; text?: string };

/** `popout`: a popout window has [주 창에서 열기] where the main window has the buttons of a new task. */
function openText(why: OpenFailure, tool: string, popout: boolean | undefined, signIn: string): Words {
  const anew = popout
    ? "새 작업은 주 창에서 시작합니다. [주 창에서 열기]를 누르세요."
    : "[터미널에서 새로 시작]을 누르거나 [같은 지시로 새 작업]으로 다시 시작하세요.";
  switch (why.type) {
    case "signIn":
      return { title: `${tool}에 로그인하지 않았습니다`, next: signIn };
    case "gone":
      return { title: "도구에 이 대화의 기록이 없습니다", next: anew };
    case "notReopened":
      return { title: "이 도구는 지난 대화를 다시 여는 기능을 밝히지 않았습니다", next: anew };
    case "inUse":
      return { title: "다른 프로그램이 이 대화를 쓰고 있습니다", next: "그 프로그램을 끝낸 뒤 [재연결]을 누르세요." };
    case "otherConversation":
      return {
        title: "도구가 다른 대화를 열어 아무것도 보내지 않았습니다",
        next: popout
          ? "[재연결]을 누르세요. 다시 같으면 [주 창에서 열기]를 누르고 그 창에서 새로 시작하세요."
          : "[재연결]을 누르세요. 다시 같으면 [터미널에서 새로 시작]을 누르세요.",
      };
    case "otherSettings":
      return {
        title: "도구가 고른 모델이나 권한을 쓰지 않아 멈췄습니다",
        next: "모델이나 권한을 다시 고른 뒤 [재연결]을 누르세요.",
      };
    case "folderFiles":
      // Nobody knows what the tool reads in a folder: the folder itself was not answered for.
      if (!why.files.length)
        return {
          title: "이 폴더에서 이 도구를 쓸지 확인하지 않았습니다",
          next: "[재연결]을 누르면 이 폴더에서 쓸지 묻습니다.",
        };
      return {
        title: "작업 폴더에 확인하지 않은 도구 설정이 있습니다",
        next: "[재연결]을 누르면 설정을 쓸지 묻습니다.",
      };
    case "tooOld":
      return {
        title: `도구 버전(${why.version})이 낮아 대화를 열 수 없습니다`,
        next: popout
          ? "도구를 업데이트한 뒤 [재연결]을 누르거나, [주 창에서 열기]를 누르고 그 창에서 새로 시작하세요."
          : "도구를 업데이트한 뒤 [재연결]을 누르거나 [터미널에서 새로 시작]을 누르세요.",
      };
    case "tool":
      return {
        title: "도구가 대화를 열지 못했습니다",
        next: "내용을 확인하고 [재연결]을 누르세요.",
        text: why.message,
      };
  }
}

export function failureText(failure: ChatFailure, tool: string, popout?: boolean, signIn = toolText("").signIn): Words {
  switch (failure.type) {
    case "start":
      return { title: "대화를 시작하지 못했습니다", next: "[재연결]을 누르세요.", text: failure.text };
    case "prepare":
      return {
        title: `준비 명령이 실패했습니다(종료 코드 ${failure.code})`,
        next: "대화의 출력을 보고 고친 뒤 [재연결]을 누르세요.",
      };
    case "lost":
      return {
        title: "답변 중에 도구가 종료되었습니다",
        next: "[재연결]하면 이 대화를 이어서 엽니다. 지시는 저절로 보내지 않습니다.",
      };
    case "open":
      return openText(failure.why, tool, popout, signIn);
  }
}

/** Failures that opening again may not get past: [터미널에서 새로 시작] is offered. */
export function startAgain(failure: ChatFailure): boolean {
  const lasting = ["gone", "notReopened", "otherConversation", "otherSettings", "tooOld"];
  return failure.type === "open" && lasting.includes(failure.why.type);
}

export const SETTING: Record<SettingKey, string> = { model: "모델", effort: "추론", permission: "권한" };

/** What the status line says of a conversation, by the row that `chatStatus` found. `undefined`: nothing. */
export function statusText(
  { row, actions }: ChatStatus,
  {
    chat,
    ...at
  }: { chat?: ChatConversation; reason: string | null; tool: string; preparing: boolean; popout?: boolean },
): Words | undefined {
  /** It took too long, or cannot go on: opening the tool again helps. */
  const stuck = actions.includes("reopen");
  const setting = (state: PendingState) => chat?.pending.find((pending) => pending.state === state);
  const line = (): string | undefined => {
    switch (row) {
      case 3:
        return "대화의 상태를 읽지 못했습니다";
      case 6:
        return "Devbox가 이 대화의 도구와 통신하지 못합니다. 내용은 볼 수 있습니다. [재연결]하면 그 도구를 끝내고 이 대화를 이어서 엽니다.";
      case 7:
        if (chat?.waitsTool) return "Codex가 대화를 놓아주기를 기다립니다";
        return at.preparing ? "준비 명령을 실행하는 중…" : "대화를 여는 중…";
      case 8:
        return "도구가 중단에 답하지 않습니다.";
      case 9:
        return "중단하는 중…";
      case 10:
        return "문맥을 압축하는 중…";
      case 11:
        return "답을 기다리는 중";
      case 12:
        return "답변 중";
      case 13:
        return stuck ? "도구가 압축을 시작했다는 표시가 없습니다." : "문맥을 압축하는 중…";
      case 14:
        return stuck ? "도구가 지시를 받았다는 표시가 없습니다." : "지시를 보내는 중…";
      case 17:
        return `${SETTING[setting("confirm")!.key]}을 바꾸려면 도구를 다시 열어야 합니다. 실행 중인 작업이 있어 기다립니다.`;
      case 18:
        return `${toCheck(chat?.tool)} 바꾼 설정을 적용합니다.`;
      case 19:
        return "도구가 바꾼 설정에 답하지 않습니다.";
      case 20:
        return "바꾼 설정을 확인하는 중…";
      case 21:
        return "도구를 꺼 두었습니다. 지시를 보내면 이 대화를 이어서 엽니다.";
    }
  };
  if (row === 5 && chat?.failure) return failureText(chat.failure, at.tool, at.popout, toolText(chat.tool).signIn);
  if (row === 5) return { title: failureLabel(at.reason, true) };
  if (row === 16 && chat) {
    const { key, value, message } = setting("refused")!;
    return {
      title: `${SETTING[key]}을 ${towardValue(chat, key, value)} 바꾸지 못했습니다${message ? `: ${message}` : ""}`,
      // The daemon sends nothing until then.
      next: "보내려면 다른 값을 고르거나 [변경 취소]를 누르세요.",
    };
  }
  if (row === 4 && chat?.needsNewTask) {
    const failure = chat.failure ? failureText(chat.failure, at.tool) : { title: failureLabel(at.reason, true) };
    const uncertain = chat.process === "unknown" && (!chat.failure || chat.failure.type === "start");
    const main = at.popout ? "[주 창에서 열기]를 누른 뒤 " : "";
    return {
      ...failure,
      title: uncertain ? "대화가 시작됐는지 확인할 수 없습니다" : failure.title,
      next: `먼저 작업 상태를 확인하세요. ${main}[같은 지시로 새 작업]을 눌러 작업 폴더와 설정을 다시 검토하고 승인하세요.`,
    };
  }
  if (row === 4)
    return {
      title: failureLabel(at.reason, true),
      next: at.popout
        ? "[주 창에서 열기]를 누르고 그 창에서 [같은 지시로 새 작업]을 누르세요."
        : "[같은 지시로 새 작업]으로 다시 시작하세요.",
    };
  const title = line();
  return title === undefined ? undefined : { title };
}

export function pictureAdvice(original: string, handover = HANDOVER): string {
  return handover ? "그때는 [다른 도구로 인계]로 새 대화를 시작하세요." : original;
}

const NOTICE: Record<Exclude<NoticeCode, "tool">, string> = {
  newConversation: "도구에 이전 대화가 없어 새 대화로 시작했습니다",
  startedByTool: "도구가 스스로 시작함",
  toolEnded: "답변 중에 도구가 종료되었습니다",
  outputLost: "Devbox가 꺼져 있는 동안의 출력 일부를 저장하지 못했습니다",
  lineTooLong: "너무 긴 출력 한 줄을 건너뛰었습니다",
  unknownRequest: "도구가 보낸 요청을 지원하지 않아 거절했습니다",
  turnFailed: "답변을 끝내지 못했습니다",
  retrying: "다시 시도하는 중",
  endedQuietly: "도구가 끝을 알리지 않아, 조용해진 뒤 끝난 것으로 보았습니다",
  turnStopped: "답변을 중단했습니다",
  requestLost: "도구가 기다리는 요청을 확인하지 못했습니다. 중단한 뒤 다시 지시하세요",
  interruptFailed: "중단하지 못했습니다",
  compactFailed: "문맥을 압축하지 못했습니다",
  delegationOff: "새 대화로 열려 작업 위임을 껐습니다",
  askerRefused: "다른 프로그램이 위임 도구를 부르려 해서 막았습니다",
  delegationVersion: "이 도구 버전에서는 작업 위임을 확인하지 못해 껐습니다",
  idleStopOff: "이 도구의 대화를 다시 열지 못해, 쉬는 대화의 도구를 자동으로 끝내지 않습니다",
  importUnreadable: "대화 항목 일부를 읽지 못했습니다",
  importCut: "대화가 길어 앞부분은 가져오지 않았습니다",
};
/** The notices whose words of the tool follow ours. */
const WITH_TEXT = new Set<NoticeCode>(["unknownRequest", "turnFailed", "retrying", "compactFailed"]);

export function noticeText(body: Extract<ChatItemBody, { kind: "notice" }>): string {
  if (body.code === "importUnreadable" && /^\d+$/.test(body.text)) return `대화 항목 ${body.text}개를 읽지 못했습니다`;
  // A code of a later daemon is not in the table.
  const ours = body.code === "tool" ? undefined : (NOTICE[body.code] as string | undefined);
  if (!ours) return body.text || "알림";
  return WITH_TEXT.has(body.code) && body.text ? `${ours}: ${body.text}` : ours;
}

/** What of the folder waits for an answer. */
const toCheck = (tool = "") =>
  toolText(tool).folder ? "폴더의 도구 설정을 확인해야" : "이 폴더에서 이 도구를 쓸지 확인해야";

const PAUSED: Record<Exclude<PauseReason, "trust">, string> = {
  user: "보낼 지시를 멈췄습니다",
  interrupted: "중단해서 보낼 지시를 멈췄습니다",
  failed: "답변이 실패해 보낼 지시를 멈췄습니다",
  restarted: "Devbox가 다시 시작되어 보낼 지시를 멈췄습니다",
  ended: "도구가 종료되어 보낼 지시를 멈췄습니다",
  replaced: "새 대화로 바뀌어 보낼 지시를 멈췄습니다",
  returned: "보내지 못한 지시가 있어 보낼 지시를 멈췄습니다",
  unknown: "전달을 확인하지 못한 지시가 있어 보낼 지시를 멈췄습니다",
  setting: "바꾼 설정이 적용되지 않아 보낼 지시를 멈췄습니다",
  seats: "함께 실행할 수 있는 맡긴 작업이 차서 예약을 멈췄습니다",
  folder: "같은 폴더에서 다른 작업이 실행 중이라 예약을 멈췄습니다",
};

export function pausedText(reason: PauseReason, tool: string): string {
  if (reason === "trust") return `${toCheck(tool)} 이어 갑니다`;
  // A reason of a later daemon is not in the table.
  return (PAUSED[reason] as string | undefined) ?? PAUSED.user;
}

export function changeText(change: ChatFileChange): string {
  switch (change.type) {
    case "add":
      return "추가";
    case "edit":
      return "수정";
    case "write":
      return "쓰기";
    case "delete":
      return "삭제";
    case "move":
      return `이동 → ${change.to}`;
  }
}

const CHOICE: Record<ChatChoice, string> = {
  allowOnce: "이번만 허용",
  allowChat: "이 대화에서 계속 허용",
  refuse: "거절",
  refuseAndStop: "거절하고 중단",
  accept: "확인",
};

export function choiceLabel(choice: ChatChoice): string {
  return CHOICE[choice];
}

const DONE: Record<ChatChoice, string> = {
  allowOnce: "허용함",
  allowChat: "이 대화에서 계속 허용함",
  refuse: "거절함",
  refuseAndStop: "거절함",
  accept: "답함",
};

export const ANSWERING = "답을 보내는 중…";
/** The choice of the tool's own that was made. */
function pickedOption({ options, state }: ChatRequest): ToolOption | undefined {
  if (!options || state.type !== "answered" || state.answer.type !== "fields") return undefined;
  const [picked] = state.answer.fields;
  return options.find(({ value }) => value === picked?.values[0]);
}
/** What became of a request. */
export function stateLine(request: ChatRequest): string {
  const { state } = request;
  switch (state.type) {
    case "open":
      return "답을 기다립니다";
    case "answering":
      return ANSWERING;
    case "answered": {
      if (state.answer.type === "choice") return DONE[state.answer.choice];
      const picked = pickedOption(request);
      if (!picked) return "답함";
      // A tool may call an option that allows [거절]: the words alone do not say what was answered.
      return picked.refuses
        ? `도구의 단추로 거절함: ${picked.label}`
        : `도구의 단추로 답함: ${picked.label} (거절이라고 밝히지 않은 답)`;
    }
    case "gone":
      return "답하지 않고 끝난 요청입니다";
  }
}

const ROW: Record<Exclude<ChatItemBody["kind"], "answer" | "request">, string> = {
  user: "나",
  thinking: "생각",
  plan: "계획",
  command: "명령",
  files: "파일 변경",
  tool: "도구 사용",
  compaction: "문맥 압축",
  preparation: "준비 명령",
  notice: "알림",
  hidden: "표시하지 않는 항목",
};

/** What a row is called. `tool`: the label of the tool that answers. */
export function rowName(body: ChatItemBody, tool: string, byParent = false): string {
  if (body.kind === "user" && byParent) return "맡긴 대화의 지시";
  if (body.kind === "answer") return tool;
  if (body.kind === "request") return body.ask.type === "permission" ? "승인 요청" : "질문";
  return ROW[body.kind];
}
