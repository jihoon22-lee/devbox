import { useQuery } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import type { RpcError } from "../../rpc/client";
import type { NoteHit, NoteHits } from "../../rpc/gen/rpc";
import { useTopicInvalidation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";

/**
 * The notes holding `text`, asked once it has rested for 200 ms, in the daemon's order. Until the
 * answer for this very text is in, the rows of the answer before stay; an empty one does not, as it
 * says nothing about other text. Blank text forgets them.
 */
export function useNoteSearch(text: string): { items?: NoteHit[]; truncated: boolean; error: RpcError | null } {
  const { client, state, generation } = useRpcSession();
  const blank = !text.trim();
  const [asked, setAsked] = useState("");
  useEffect(() => {
    if (blank) {
      setAsked("");
      return;
    }
    const timer = setTimeout(() => setAsked(text), 200);
    return () => clearTimeout(timer);
  }, [text, blank]);
  useTopicInvalidation("search.changed", [["search.notes"]]);
  const params = { text: asked, limit: 50 };
  const query = useQuery<NoteHits, RpcError>({
    queryKey: ["search.notes", params],
    queryFn: ({ signal }) => client.call("search.notes", params, { signal }),
    enabled: state === "ready" && asked !== "",
    // Nobody hears of a change while no results are on screen, so a kept answer is read again.
    staleTime: 0,
    networkMode: "always",
    retry: false,
    meta: { generation },
  });
  // Not the query library's previous data: that would outlive the text being cleared.
  const last = useRef<NoteHits>(undefined);
  const current = !blank && asked === text;
  if (blank) last.current = undefined;
  else if (current && query.data) last.current = query.data;
  const shown = current && query.data ? query.data : last.current?.items.length ? last.current : undefined;
  return { items: shown?.items, truncated: shown?.truncated ?? false, error: current ? query.error : null };
}
