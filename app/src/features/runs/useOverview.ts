import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";
import type { RpcError } from "../../rpc/client";
import type { Overview, OverviewQuery, UnavailableOwner } from "../../rpc/gen/rpc";
import { pacersOf, useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { isListCollapsed, useLayout } from "../../shell/layout";
import { usePageVisible } from "../../shell/visibility";
import type { Scope } from "../projects/store";
import { ownerKey } from "./overview";
import type { RunFilter } from "./runFilterStore";

const DEBOUNCE_MS = 150;
const UNREAD_MS = 30_000;

/** Containers and user services are not rows of the overview. */
const isListed = (kind: RunFilter["kind"]) => kind !== "container" && kind !== "unit";

/** The filter once typing and choosing have paused. */
function useSettled({ text, state, kind }: RunFilter): RunFilter {
  const [settled, setSettled] = useState<RunFilter>({ text, state, kind });
  useEffect(() => {
    const timer = setTimeout(
      () =>
        setSettled((old) =>
          old.text === text && old.state === state && old.kind === kind ? old : { text, state, kind },
        ),
      DEBOUNCE_MS,
    );
    return () => clearTimeout(timer);
  }, [text, state, kind]);
  return settled;
}

/**
 * The run overview of one scope. It is read while the list can be seen, again after each change (at
 * most once a second), and every 30 seconds while a project could not be read.
 */
export function useOverview(
  scope: Scope,
  filter: RunFilter,
): {
  data?: Overview;
  readMs?: number;
  unread: UnavailableOwner[];
  error: RpcError | null;
  pending: boolean;
  /** `data` answers a filter: what it lacks may only be hidden. */
  narrowed: boolean;
  /** `data` does not yet answer this scope and filter, or is being read again. */
  fetching: boolean;
  retry(): void;
} {
  const qc = useQueryClient();
  const visible = usePageVisible();
  const collapsed = useLayout(isListCollapsed);
  const shown = visible && !collapsed;
  const settled = useSettled(filter);
  const listed = isListed(filter.kind);
  const enabled = shown && listed && isListed(settled.kind);
  const query: OverviewQuery = {
    scope,
    text: settled.text.trim() || null,
    kinds: settled.kind && settled.kind !== "container" && settled.kind !== "unit" ? [settled.kind] : [],
    states: settled.state ? [settled.state] : [],
    cursor: null,
  };
  const key = ["runtime.overview", query] as const;
  const read = useRpcQuery("runtime.overview", query, { enabled });
  useTopicInvalidation("runtime.changed", [key], { paced: true });
  useTopicInvalidation("projects.changed", [key], { paced: true });
  const retry = useCallback(() => {
    for (const pacer of pacersOf(qc, ["runtime.overview"])) pacer.now();
  }, [qc]);

  // Rows stay while another filter of the same scope is read; another scope starts empty.
  const scopeKey = scope.kind === "project" ? `project:${scope.id}` : scope.kind;
  const kept = useRef<{ scope: string; data: Overview; narrowed: boolean }>(undefined);
  const narrowed = !!(query.text || query.kinds.length || query.states.length);
  if (read.data) kept.current = { scope: scopeKey, data: read.data, narrowed };
  const data = listed ? (read.data ?? (kept.current?.scope === scopeKey ? kept.current.data : undefined)) : undefined;

  // A project the call had no time for is not yet a failure: only two answers in a row make it one.
  const answers = useRef({
    scope: "",
    data: undefined as Overview | undefined,
    missed: new Set<string>(),
    again: new Set<string>(),
    more: false,
  });
  if (data && data !== answers.current.data) {
    const before = answers.current.scope === scopeKey ? answers.current.missed : new Set<string>();
    const missed = new Set(
      data.unavailable.filter((item) => item.reason.kind === "notReached").map((item) => ownerKey(item.owner)),
    );
    const again = new Set([...missed].filter((item) => before.has(item)));
    answers.current = { scope: scopeKey, data, missed, again, more: again.size < missed.size };
  }
  const unread = (data?.unavailable ?? []).filter(
    (item) => item.reason.kind !== "notReached" || answers.current.again.has(ownerKey(item.owner)),
  );
  useEffect(() => {
    if (!data || !answers.current.more) return;
    answers.current.more = false;
    for (const pacer of pacersOf(qc, ["runtime.overview"])) pacer.changed();
  }, [data, qc]);

  const waiting = enabled && unread.length > 0;
  useEffect(() => {
    if (!waiting) return;
    const timer = setInterval(retry, UNREAD_MS);
    return () => clearInterval(timer);
  }, [waiting, retry]);

  // Shown again, the list is read at once. Runs after the query's own effect: a stale answer is
  // already being read by then, and one read is enough.
  const was = useRef(shown);
  useEffect(() => {
    if (was.current === shown) return;
    was.current = shown;
    if (shown && !qc.isFetching({ queryKey: key, exact: true })) retry();
  });

  return {
    data,
    readMs: data?.readMs,
    unread,
    error: listed ? read.error : null,
    pending: listed && !data && !read.error,
    narrowed: read.data ? narrowed : (kept.current?.narrowed ?? false),
    fetching:
      // Rows read before the list was hidden or folded answer nothing that happens now.
      !enabled ||
      !read.data ||
      read.isFetching ||
      settled.text !== filter.text ||
      settled.state !== filter.state ||
      settled.kind !== filter.kind,
    retry,
  };
}
