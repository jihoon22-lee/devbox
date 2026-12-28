import type { CollectionExpect } from "../../../rpc/gen/rpc";
import { SendFailure } from "./backend";

/** Keep only the target. A missing reply can outlive the editor that started the write. */
export interface WriteTarget {
  name: string;
  path: string;
  kind: CollectionExpect["kind"];
}

export interface DraftWrites {
  saving?: WriteTarget;
  unconfirmed?: WriteTarget;
}

// A definite refusal only ends this attempt. It cannot resolve an earlier lost reply.
const refused = new Set([
  "api.collection_conflict",
  "api.collection_path_invalid",
  "api.collection_too_large",
  "api.project_not_found",
  "api.storage_sensitive_body",
  "invalid_params",
  "daemon_restarting",
  "request_capacity",
  "method_not_found",
  "hello_required",
]);
export function failedWrite(target: WriteTarget, error: unknown): DraftWrites {
  return error instanceof SendFailure && refused.has(error.code)
    ? { saving: undefined }
    : { saving: undefined, unconfirmed: target };
}

/** A refreshed list must never turn a retry into another numbered copy. CAS still guards stale lists. */
export function creationPath(previous: WriteTarget | undefined, name: string, used: Set<string>, choose: () => string) {
  if (previous?.name !== name) return choose();
  if (used.has(previous.path.toLowerCase())) throw new SendFailure("api.collection_conflict");
  return previous.path;
}

export function writeWarning(target: WriteTarget, path: string | null) {
  return target.path === path
    ? "저장 결과를 확인하지 못했습니다. 다시 읽으면 현재 편집 내용이 파일 내용으로 바뀝니다."
    : `저장 결과를 확인하지 못했습니다. 컬렉션에서 ${target.path} 파일을 확인해 주세요. 새 파일을 만들려면 이름을 바꿔 주세요.`;
}
