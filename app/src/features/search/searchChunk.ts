import type { Scope, SearchChunk, SearchHit, SearchWarning } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";

function validRange(range: unknown, length: number): boolean {
  return (
    Array.isArray(range) &&
    range.length === 2 &&
    range.every(Number.isSafeInteger) &&
    range[0] >= 0 &&
    range[0] <= range[1] &&
    range[1] <= length
  );
}

export const scopeNames: Record<Scope, string> = { notes: "노트", files: "파일 이름", code: "코드" };
export const scopes = Object.keys(scopeNames) as Scope[];
export const warningMessages: Record<SearchWarning, string> = {
  indexUnavailable: "검색 색인을 읽지 못했습니다.",
  listingUnavailable: "파일 목록을 끝까지 읽지 못했습니다.",
  notesDisabled: messageText("search.notes_disabled"),
  projectsUnavailable: "프로젝트 목록을 읽지 못했습니다.",
  scanIncomplete: "검색 대상 검사를 마치지 못했습니다.",
};

export function readSearchChunk(line: string): SearchChunk {
  const p: unknown = JSON.parse(line);
  if (!p || typeof p !== "object") throw Error("invalid search chunk");
  const chunk = p as SearchChunk;
  if (
    !scopes.includes(chunk.scope) ||
    typeof chunk.rev !== "string" ||
    !/^\d+$/.test(chunk.rev) ||
    typeof chunk.done !== "boolean" ||
    typeof chunk.truncated !== "boolean" ||
    (chunk.warnings !== undefined &&
      (!Array.isArray(chunk.warnings) ||
        chunk.warnings.some((warning) => typeof warning !== "string" || !Object.hasOwn(warningMessages, warning)))) ||
    !Array.isArray(chunk.items) ||
    chunk.items.length > 50
  )
    throw Error("invalid search chunk");
  for (const hit of chunk.items) {
    if (
      !hit ||
      typeof hit.root !== "string" ||
      typeof hit.path !== "string" ||
      (hit.title !== null && typeof hit.title !== "string") ||
      (hit.line !== null && (!Number.isSafeInteger(hit.line) || hit.line < 1)) ||
      typeof hit.snippet !== "string" ||
      !Array.isArray(hit.rangesUtf16) ||
      (hit.titleRangesUtf16 !== undefined &&
        (!Array.isArray(hit.titleRangesUtf16) ||
          !hit.titleRangesUtf16.every((range) => validRange(range, hit.title?.length ?? 0)))) ||
      (hit.found !== undefined &&
        (!hit.found ||
          !Number.isSafeInteger(hit.found.atUtf16) ||
          hit.found.atUtf16 < 0 ||
          typeof hit.found.text !== "string" ||
          !hit.found.text)) ||
      (hit.columnUtf16 !== undefined && (!Number.isSafeInteger(hit.columnUtf16) || hit.columnUtf16 < 0))
    )
      throw Error("invalid search result");
    for (const range of hit.rangesUtf16)
      if (!validRange(range, hit.snippet.length)) throw Error("invalid search range");
  }
  return chunk;
}
export const hitKey = (hit: SearchHit) => JSON.stringify([hit.root, hit.path, hit.line]);
/** The project a code or file-name hit lives in (`project:<id>` roots), by name; notes have none. */
export function projectOf(hit: SearchHit, nameOf: (id: string) => string): string | undefined {
  return hit.root.startsWith("project:") ? nameOf(hit.root.slice("project:".length)) : undefined;
}
