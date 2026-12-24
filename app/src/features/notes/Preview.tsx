import { useEffect, useState } from "react";
import { RpcError } from "../../rpc/client";
import type { RenderedNote } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { useRpcSession } from "../../rpc/RpcProvider";
import { useKeptScroll } from "../../workbench/kept";

import { RenderedPreview } from "./RenderedPreview";
import { useNoteLinks } from "./useNoteLinks";

const DEBOUNCE_MS = 250;
/**
 * Rendered Markdown of the current buffer (`notes.render` with the note path, so relative
 * images resolve from its folder). Latest request wins and results are not cached: a render
 * can be several MiB. Links never navigate the app window: `useNoteLinks` follows them.
 */
export function Preview({
  path,
  text,
  onOpenNote,
}: {
  path: string;
  text: string;
  onOpenNote(path: string, show?: "behind"): void;
}) {
  const { client, state } = useRpcSession();
  const [result, setResult] = useState<RenderedNote>();
  const [error, setError] = useState<string>();
  const scroll = useKeptScroll("preview");
  useEffect(() => {
    if (state !== "ready") return;
    let live = true;
    const timer = setTimeout(() => {
      client.call("notes.render", { path, text }).then(
        (rendered) => {
          if (!live) return;
          setResult(rendered);
          setError(undefined);
        },
        (failure) => {
          if (!live) return;
          const e = failure instanceof RpcError ? failure : new RpcError("internal");
          setError(messageText(e.code, e.detail, e.diagnosticId));
        },
      );
    }, DEBOUNCE_MS);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [client, state, path, text]);
  const { follow, choice } = useNoteLinks(path, onOpenNote);
  return (
    <>
      <RenderedPreview result={result} error={error} onNoteLink={follow} scrollRef={scroll} />
      {choice}
    </>
  );
}
