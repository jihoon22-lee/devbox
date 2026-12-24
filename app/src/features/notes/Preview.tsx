import { useEffect, useState } from "react";
import { RpcError } from "../../rpc/client";
import type { RenderedNote } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { useRpcSession } from "../../rpc/RpcProvider";
import { useKeptScroll } from "../../workbench/kept";
import { useDocuments } from "../documents/store";
import { noteKey } from "./notePaths";
import { RenderedPreview } from "./RenderedPreview";
import { useNoteLinks } from "./useNoteLinks";

const DEBOUNCE_MS = 250;
/**
 * Rendered Markdown of the current buffer (`notes.render` with the note path, so relative
 * images resolve from its folder). Latest request wins and results are not cached: a render
 * can be several MiB. Links never navigate the app window: `useNoteLinks` follows them.
 */
export function Preview({ path, onOpenNote }: { path: string; onOpenNote(path: string, show?: "behind"): void }) {
  const { client, state } = useRpcSession();
  const [result, setResult] = useState<RenderedNote>();
  const [error, setError] = useState<string>();
  const scroll = useKeptScroll("preview");
  const there = useDocuments((docs) => !!docs.find(noteKey(path)));
  // Read from the store, not as a prop: a key typed draws nothing until the daemon answered.
  useEffect(() => {
    if (state !== "ready") return;
    let live = true;
    let sent: string | undefined;
    let asked = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const ask = () => {
      const text = useDocuments.getState().find(noteKey(path))?.text;
      if (text === undefined || text === sent) return;
      sent = text;
      const mine = ++asked;
      clearTimeout(timer);
      timer = setTimeout(() => {
        client.call("notes.render", { path, text }).then(
          (rendered) => {
            if (!live || mine !== asked) return;
            setResult(rendered);
            setError(undefined);
          },
          (failure) => {
            if (!live || mine !== asked) return;
            const e = failure instanceof RpcError ? failure : new RpcError("internal");
            setError(messageText(e.code, e.detail, e.diagnosticId));
          },
        );
      }, DEBOUNCE_MS);
    };
    ask();
    const off = useDocuments.subscribe(ask);
    return () => {
      live = false;
      off();
      clearTimeout(timer);
    };
  }, [client, state, path]);
  const { follow, choice } = useNoteLinks(path, onOpenNote);
  if (!there) return null;
  return (
    <>
      <RenderedPreview result={result} error={error} onNoteLink={follow} scrollRef={scroll} />
      {choice}
    </>
  );
}
