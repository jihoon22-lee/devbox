// What a card may offer, by what it can show. A mistake here allows what nobody saw: in doubt a card only refuses.
import type { ChatChoice, ChatFile, ChatItemBody, ChatRequest, PermissionAction } from "../../../rpc/gen/rpc";
import { parseUnifiedDiff } from "../../../ui/diff";

export const refuses = (choice: ChatChoice) => choice === "refuse" || choice === "refuseAndStop";

/** Whether all that is asked can be shown. */
export function isWhole({ ask, complete }: ChatRequest): boolean {
  if (!complete) return false;
  if (ask.type === "question") return !!ask.text.trim() || ask.fields.length > 0;
  if (!ask.subject.trim() && !ask.files.length) return false;
  return ask.files.every(({ change, diff, leftOut }) => !leftOut && (change.type !== "edit" || !!diff.trim()));
}

/** Whether there may be a button that allows, or a form. */
export function allowed(request: ChatRequest, shown: string | undefined): boolean {
  return request.state.type === "open" && !!shown && isWhole(request);
}

const TITLE: Record<PermissionAction, string> = {
  command: "명령을 실행하려고 합니다",
  files: "파일을 바꾸려고 합니다",
  access: "권한을 더 요청합니다",
  tool: "도구를 쓰려고 합니다",
};

/** `before`: the row right before the request. */
export function cardTitle({ ask }: ChatRequest, before: ChatItemBody | undefined): string {
  if (ask.type === "question") return "질문에 답해 주세요";
  if (ask.action === "tool" && before?.kind === "plan" && before.text === ask.subject)
    return "계획대로 시작하려고 합니다";
  return TITLE[ask.action];
}

export const linesOf = (diff: string) => (diff ? diff.replace(/\n$/, "").split("\n") : []);
export const lineCount = ({ diff }: ChatFile) => linesOf(diff).length;

/** How many lines of each file are drawn, when all of them together have `most`. */
export function drawnLines(files: ChatFile[], most: number): number[] {
  let left = most;
  return files.map((file) => {
    const lines = Math.min(lineCount(file), left);
    left -= lines;
    return lines;
  });
}

/**
 * Whether `ChatDiff` draws every line of a change. It counts the lines of the text only: one of Git's own
 * (`@@`, `\`) that stands where none belongs is left out without a word.
 */
export function everyLineShows(diff: string): boolean {
  const own = linesOf(diff).filter((line) => line.startsWith("@@") || line.startsWith("\\"));
  const parts = parseUnifiedDiff(`diff --git a/x b/x\n${diff}`).flatMap((file) => file.hunks);
  const drawn = parts.map(({ lines }) => (lines.length ? 1 + lines.filter(({ kind }) => kind === "meta").length : 0));
  return drawn.reduce((sum, lines) => sum + lines, 0) === own.length;
}
