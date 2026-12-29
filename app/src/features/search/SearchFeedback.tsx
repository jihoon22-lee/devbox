import type { RefObject } from "react";
import type { Scope } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { Button } from "../../ui";
import { scopeNames, scopes, warningMessages } from "./searchChunk";
import type { useSearchStream } from "./useSearchStream";

/** An empty scope is conclusive only after a complete response without warnings or limits. */
export function SearchFeedback({
  result,
  input,
  limited,
  empty,
}: {
  result: ReturnType<typeof useSearchStream>;
  input: RefObject<HTMLInputElement | null>;
  limited?: Scope;
  empty?: string;
}) {
  const { error, warnings, refreshing, waiting, rev, retry } = result;
  if (waiting) return <p role="status">연결이 복구되면 다시 검색합니다.</p>;
  if (refreshing) return null;
  const truncated = limited && !result.truncated.includes(limited) ? [...result.truncated, limited] : result.truncated;
  // Both the notes and global file scopes can require the same settings fix.
  const disabled = scopes.filter((scope) => warnings[scope]?.includes("notesDisabled"));
  const failed = scopes.flatMap((scope) => {
    const issues = warnings[scope]?.filter((warning) => warning !== "notesDisabled");
    return issues?.length ? [{ scope, issues }] : [];
  });
  const hasProblem = error || disabled.length > 0 || failed.length > 0;
  const canRetry = error
    ? error.code !== "search.disabled" && error.code !== "search.notes_disabled"
    : failed.length > 0;
  const retrySearch = () => {
    input.current?.focus();
    retry();
  };
  return (
    <>
      {hasProblem && (
        <div role="alert">
          {error && <p>{messageText(error.code, error.detail, error.diagnosticId)}</p>}
          {!error && disabled.length > 0 && (
            <p>
              <strong>{disabled.map((scope) => scopeNames[scope]).join(" · ")} 검색</strong>{" "}
              {warningMessages.notesDisabled}
            </p>
          )}
          {!error &&
            failed.map(({ scope, issues }) => (
              <p key={scope}>
                <strong>{scopeNames[scope]} 검색</strong> {issues.map((warning) => warningMessages[warning]).join(" ")}
              </p>
            ))}
          {canRetry && <Button onClick={retrySearch}>다시 시도</Button>}
        </div>
      )}
      {truncated.length > 0 && (
        <p>
          {truncated.map((scope) => scopeNames[scope]).join(" · ")} 검색 결과가 많아 일부만 표시했습니다. 검색어를 더
          구체적으로 입력하세요.
        </p>
      )}
      {empty && rev && !hasProblem && !truncated.length && <p>{empty}</p>}
    </>
  );
}
