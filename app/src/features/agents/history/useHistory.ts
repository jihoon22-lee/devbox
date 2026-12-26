import { keepPreviousData, useInfiniteQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useMemo, useRef } from "react";
import type { RpcClient, RpcError } from "../../../rpc/client";
import type { AgentHistoryEntry, AgentHistoryPage, GetAgentHistory } from "../../../rpc/gen/rpc";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { usePageVisible } from "../../../shell/visibility";
import { scopeOf, useCurrentProject } from "../../projects/store";
import { type AgentPlace, chosenPlace } from "../model";
import { useDeleted, wasDeleted } from "./deleted";
import { dayStart, questionText } from "./historyText";

/** The days are of this computer, "YYYY-MM-DD"; `to` lasts to its end. */
export interface HistoryAsk {
  text: string;
  profile: string;
  place: AgentPlace;
  from?: string;
  to?: string;
}

/** A page with the question it answers: the rows of the question before stay while a new one is asked. */
interface Page extends AgentHistoryPage {
  asked: GetAgentHistory;
}

const METHOD = "agents.history";
const FILLING_MS = 3000;

/** A page may come without a row and still have a next one: nobody could scroll to that one's end. */
async function readPage(
  client: RpcClient,
  asked: GetAgentHistory,
  from: string | null,
  signal: AbortSignal,
): Promise<Page> {
  let cursor = from;
  let filling = false;
  for (;;) {
    const page = await client.call(METHOD, cursor === null ? asked : { ...asked, cursor }, { signal });
    filling ||= page.filling;
    const items = page.items.filter((row) => !wasDeleted(row.id));
    if (items.length || page.next === null) return { ...page, items, filling, asked };
    cursor = page.next;
  }
}

/** Reads all pages again when something was closed or deleted, also in another window. */
function useChanges(): (fetching: boolean) => void {
  const session = useRpcSession();
  const { client } = session;
  const qc = useQueryClient();
  const missed = useRef(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `restoring` is a live getter of the session.
  useEffect(() => {
    const changed = () => {
      // Starting over at each change would never end a long list while tasks keep changing.
      if (qc.isFetching({ queryKey: [METHOD], type: "active" })) missed.current = true;
      else void qc.invalidateQueries({ queryKey: [METHOD] });
    };
    // After a lost connection every active query is read again anyway.
    const again = () => !session.restoring && changed();
    const offs = [
      client.subscribe("agents.changed", changed, again),
      client.subscribe("agents.history_deleted", changed, again),
    ];
    return () => {
      for (const off of offs) off();
    };
  }, [client, qc]);
  return (fetching) => {
    if (fetching || !missed.current) return;
    missed.current = false;
    void qc.invalidateQueries({ queryKey: [METHOD] });
  };
}

export function useHistory(ask: HistoryAsk): {
  rows: AgentHistoryEntry[];
  more: boolean;
  loadMore(): void;
  /** Some past tasks cannot be found yet. */
  filling: boolean;
  /** The rows are not those of `ask` yet. */
  busy: boolean;
  error?: RpcError;
  /** Reads what `error` is about again. */
  retry(): void;
  /** What the rows answer. */
  answered?: GetAgentHistory;
} {
  const { client, state, generation } = useRpcSession();
  const visible = usePageVisible();
  const scope = scopeOf(useCurrentProject());
  const place = chosenPlace(ask.place, scope);
  const asked: GetAgentHistory = {
    text: questionText(ask.text),
    ...(ask.profile && { profile: ask.profile }),
    ...(place && { place }),
    fromMs: dayStart(ask.from),
    toMs: dayStart(ask.to, 1),
  };
  // Before the first question, so that nothing falls between its answer and the first change.
  const caughtUp = useChanges();
  const query = useInfiniteQuery({
    // The whole question: an answer can only land with its own.
    queryKey: [METHOD, asked],
    queryFn: ({ pageParam, signal }) => readPage(client, asked, pageParam, signal),
    initialPageParam: null as string | null,
    getNextPageParam: (page: Page) => page.next,
    placeholderData: keepPreviousData,
    enabled: state === "ready" && visible,
    networkMode: "always",
    retry: false,
    staleTime: 0,
    refetchInterval: ({ state: { data } }) => (data?.pages.some((page) => page.filling) ? FILLING_MS : false),
    meta: { generation },
  });
  const { data, isFetching, isPlaceholderData, isFetchNextPageError, hasNextPage, fetchNextPage, refetch } = query;
  useEffect(() => caughtUp(isFetching));
  const forgotten = useDeleted();
  const rows = useMemo(() => {
    // A task that closed again between two pages is in both.
    const known = new Map<string, AgentHistoryEntry>();
    for (const page of data?.pages ?? [])
      for (const row of page.items) if (!forgotten.has(row.id) && !known.has(row.id)) known.set(row.id, row);
    return [...known.values()];
  }, [data, forgotten]);
  const next = () => void fetchNextPage({ cancelRefetch: false });
  return {
    rows,
    more: hasNextPage && !isPlaceholderData && !isFetching && !query.isError,
    loadMore: next,
    filling: !!data?.pages.some((page) => page.filling),
    busy: isPlaceholderData || query.isPending,
    error: (query.error as RpcError | null) ?? undefined,
    retry: isFetchNextPageError ? next : () => void refetch({ cancelRefetch: false }),
    answered: data?.pages[0]?.asked,
  };
}
