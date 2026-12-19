import { create } from "zustand";
import { messageText } from "../../../rpc/messages";
import { SendFailure } from "./backend";
import type { Row } from "./model/draft";
import type { DraftWrites } from "./saveOutcome";

export interface Editing extends DraftWrites {
  /**
   * Which draft this is. Edits, saves and review acknowledgements copy it forward; reading a file
   * or starting a new environment gives a new one. `path` cannot tell drafts apart: two new
   * environments both have none, and a file read again has the same path as the draft before it.
   */
  draft: number;
  path: string | null;
  digest: string | null;
  name: string;
  rows: Row[];
  /** 파일에서 비밀로 표시된 행의 id. 저장할 때 `secret: true`를 다시 붙인다(행 이름을 바꿔도 유지). */
  secretIds: string[];
  /** 읽거나 저장한 때의 내용(dirty 판정 기준). */
  baseline: string;
  /** 이 PC에서 검토하지 않은 프로젝트 환경 파일. 검토 확인 전에는 송신·실행에 쓰지 않는다. */
  unreviewed?: boolean;
}
export interface RootDraft {
  editing?: Editing;
  notice?: string;
}

let drafts = 0;
export const newDraft = () => ++drafts;
export const useEnvDrafts = create<{ byRoot: Record<string, RootDraft> }>(() => ({ byRoot: {} }));
export const resetEnvDrafts = () => useEnvDrafts.setState({ byRoot: {} });

export const snapshot = (name: string, rows: Row[]) =>
  JSON.stringify([name, rows.map((r) => [r.enabled, r.name, r.value])]);
export const isDirtyEnv = (editing: Editing | undefined) =>
  !!editing && (!!editing.saving || !!editing.unconfirmed || snapshot(editing.name, editing.rows) !== editing.baseline);
/** 저장하지 않은 환경 초안 수(루트마다 하나). 앱 종료 확인(`quitGuard`)이 센다. */
export const dirtyEnvDraftCount = () =>
  Object.values(useEnvDrafts.getState().byRoot).filter((draft) => isDirtyEnv(draft.editing)).length;
export const pairs = (rows: Row[]) =>
  rows.filter((r) => r.enabled && r.name).map((r) => ({ name: r.name, value: r.value }));
/**
 * What a finished save says. When the editor no longer shows the environment that was written, the
 * notice names it, so it is not read as being about the draft in front of the user.
 */
export function savedNotice(cleared: string[], other?: string) {
  if (!cleared.length) return `${other ? `${other} ` : ""}환경을 저장했습니다.`;
  const left = `${cleared.length}개는 파일에 저장하지 않았습니다: ${cleared.join(", ")}`;
  return other
    ? `${other} 환경의 비밀 값 ${left}. 그 환경을 열어 {{secret:이름}} 참조로 바꿔 주세요.`
    : `비밀 값 ${left}. {{secret:이름}} 참조로 바꿔 주세요.`;
}
export const errorText = (error: unknown, fallback: string) =>
  error instanceof SendFailure ? messageText(error.code as never, error.detail, error.diagnosticId) : fallback;
