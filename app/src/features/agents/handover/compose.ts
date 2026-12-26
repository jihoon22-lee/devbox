import { codeOf, HIDDEN, numbered } from "../chat/unseen";
import { showControls } from "../detail/quote";
import { INPUT_BYTES } from "../limits";
import type { StartChoice } from "../start/choices";
import type { StartDraft } from "../start/startDraft";
import { startTarget } from "../start/startPlace";
import type { HandoverFacts } from "./collect";

const encoder = new TextEncoder();
export const bytes = (text: string) => encoder.encode(text).length;
const CUT = "(뒤를 줄임)";
const K = 1024;
export const NOTE_BYTES = 8 * K;
export const ANSWER_BYTES = 4 * K;
export const CHECK_NAME_BYTES = 512;

export const visibleText = (text: string) => showControls(text).text.replace(HIDDEN, (c) => codeOf(c.codePointAt(0)!));

// Leave terminal formatting intact for secrets.mask. Escaping first can split a stored value.
export function limited(text: string, max: number) {
  if (bytes(text) <= max) return text;
  const buffer = new Uint8Array(max - bytes(CUT));
  const { read } = encoder.encodeInto(text, buffer);
  return text.slice(0, read) + CUT;
}

function decisions({ answers }: HandoverFacts, chosen: number[]) {
  const parts: string[] = [];
  let remaining = 24 * K;
  for (const answer of answers) {
    if (!chosen.includes(answer.position)) continue;
    if (remaining < bytes(CUT)) break;
    const part = limited(answer.text, Math.min(ANSWER_BYTES, remaining));
    parts.push(part);
    remaining -= bytes(part) + 2;
  }
  return parts.join("\n\n") || "(고르지 않음)";
}

const RESULT = { passed: "통과", failed: "실패", stopped: "중단", running: "실행 중" };
function checksText({ checks }: HandoverFacts) {
  if (!checks) return "읽지 못함";
  if (!checks.length) return "미실행";
  return checks
    .slice(0, 20)
    .map(
      ({ name, result, atMs }) =>
        limited(numbered(name), CHECK_NAME_BYTES) +
        " · " +
        RESULT[result] +
        " · " +
        new Date(atMs).toLocaleString("ko-KR"),
    )
    .join("\n");
}

function fileList({ files, filesFrom, earlierTurns, omittedFiles = 0 }: HandoverFacts, budget: number) {
  if (!files) return "읽지 못함";
  const lines: string[] = [];
  if (filesFrom === "tool") lines.push(earlierTurns ? "도구가 알린 것 (앞의 회차가 더 있음)" : "도구가 알린 것");
  if (!files.length && !omittedFiles) lines.push("없음");
  let remaining = budget - bytes(lines.join("\n"));
  let omitted = files.length + omittedFiles;
  for (const { path, change } of files.slice(0, 200)) {
    const line = numbered(change) + " " + numbered(path);
    const size = bytes(line) + 1;
    if (size + (omitted > 1 ? bytes("외 " + (omitted - 1) + "개") + 1 : 0) > remaining) break;
    lines.push(line);
    remaining -= size;
    omitted--;
  }
  if (omitted) lines.push("외 " + omitted + "개");
  return lines.join("\n");
}

export function handoverText(facts: HandoverFacts, chosen: number[], left: string): string {
  const note = (text: string) => (text.trim() ? limited(text, NOTE_BYTES) : "(적지 않음)");
  const before = "목표\n" + note(facts.goal) + "\n\n결정\n" + decisions(facts, chosen) + "\n\n변경 파일\n";
  const after = "\n\n검증 결과\n" + checksText(facts) + "\n\n남은 문제\n" + note(left);
  return before + fileList(facts, INPUT_BYTES - bytes(before) - bytes(after)) + after;
}

export function receiverKey(draft: StartDraft, choice: StartChoice, folder: string): string {
  return JSON.stringify([
    draft.profile,
    choice.mode,
    choice.model,
    choice.effort,
    choice.permission,
    folder,
    startTarget(draft),
    draft.title,
    draft.prompt,
  ]);
}
