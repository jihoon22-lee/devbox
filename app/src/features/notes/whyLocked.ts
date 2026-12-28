import { EDITABLE } from "../documents/editorStates";
import { keyId } from "../documents/offlineJournal";
import { type DocumentsStore, useDocuments } from "../documents/store";
import { noteKey } from "./notePaths";

/** The sentences `ReadOnlyBar` shows. */
export const READ_ONLY_REASONS = {
  leased_elsewhere: "다른 창에서 편집 중입니다.",
  binary: "텍스트가 아닌 파일이라 읽기 전용으로 엽니다.",
  encoding: "UTF-8이 아닌 파일이라 읽기 전용으로 엽니다.",
  too_large: "노트가 2 MiB를 넘어 읽기 전용으로 엽니다.",
} as const;
export const READ_ONLY = "읽기 전용으로 열었습니다.";
export const CLAIM_FAILED =
  "편집권을 확인하지 못해 읽기 전용으로 열어 두었습니다. 다시 시도하거나 Ctrl+S를 눌러 주세요.";

const OPENING = "노트를 여는 중입니다.";

function lockOf({ docs, closingDocs, windowClosing }: DocumentsStore, path: string): string | undefined {
  const id = keyId(noteKey(path));
  const doc = Object.values(docs).find((other) => keyId(other.key) === id);
  if (!doc) return OPENING;
  if (closingDocs[doc.id] === "claimFailed") return CLAIM_FAILED;
  if (windowClosing || closingDocs[doc.id]) return "노트를 닫거나 다른 창으로 옮기는 중입니다.";
  if (doc.state === "Recovering") return "복구할 내용을 먼저 고르세요.";
  if (doc.state === "ReadOnly") {
    const reason = doc.readOnly?.reason;
    if (reason === "leased_elsewhere") return "다른 창에서 편집 중입니다. [여기로 가져오기]를 먼저 누르세요.";
    return reason ? READ_ONLY_REASONS[reason] : READ_ONLY;
  }
  return EDITABLE.has(doc.state) ? undefined : OPENING;
}

/** Why this note cannot be changed now; undefined when it can. Ask again right before sending. */
export function whyLocked(path: string): string | undefined {
  return lockOf(useDocuments.getState(), path);
}

export function useWhyLocked(path: string): string | undefined {
  return useDocuments((state) => lockOf(state, path));
}
