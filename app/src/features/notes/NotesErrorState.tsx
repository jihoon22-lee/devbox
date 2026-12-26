import type { RpcError } from "../../rpc/client";
import { messageFor } from "../../rpc/messages";
import { Button, ErrorState } from "../../ui";

const OFF = new Set(["notes.disabled", "search.notes_disabled"]);

/**
 * A notes panel's failed read: its code's message, next action and diagnostic ID. While notes are
 * off, the daemon answers every notes call with `notes.disabled`, and a note search with
 * `search.notes_disabled`, until it restarts, so those offer no retry.
 */
export function NotesErrorState({ error, retry }: { error: RpcError; retry(): void }) {
  const message = messageFor(error.code, error.detail);
  return (
    <ErrorState
      title={message.title}
      diagnosticId={error.diagnosticId}
      action={
        <>
          {message.action && <span>{message.action}</span>}
          {!OFF.has(error.code) && <Button onClick={retry}>다시 시도</Button>}
        </>
      }
    />
  );
}
