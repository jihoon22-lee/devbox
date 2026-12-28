import {
  hashKey,
  partialMatchKey,
  type QueryClient,
  type QueryKey,
  type UseQueryOptions,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { useEffect, useLayoutEffect, useRef } from "react";
import { usePageVisible } from "../shell/visibility";
import { readAgentList } from "./agentPages";
import { type RpcClient, RpcError } from "./client";
import { METHOD_INFO, type Methods, type Topics } from "./gen/rpc";
import { type Pacer, pacer } from "./paced";
import { readProblemPages } from "./problemPages";
import { useRpc, useRpcSession } from "./RpcProvider";
import {
  compareRev,
  invalidateIfNewer,
  revOf,
  shareByRevision,
  shareRuntimeList,
  shareTerminalLive,
} from "./revisions";
import { readOverview, readRuntimeList } from "./runtimePages";
import { readTerminalList } from "./terminalPages";

export { compareRev, invalidateIfNewer, setIfNewer } from "./revisions";

type QueryMethod = { [M in keyof Methods]: Methods[M]["kind"] extends "query" ? M : never }[keyof Methods];
type MutationMethod = { [M in keyof Methods]: Methods[M]["kind"] extends "mutation" ? M : never }[keyof Methods];
export function useRpcQuery<M extends QueryMethod>(
  method: M,
  params: Methods[M]["params"],
  opts: {
    enabled?: boolean;
    staleTime?: UseQueryOptions<Methods[M]["result"], RpcError>["staleTime"];
    refetchOnMount?: UseQueryOptions<Methods[M]["result"], RpcError>["refetchOnMount"];
    refetchInterval?: UseQueryOptions<Methods[M]["result"], RpcError>["refetchInterval"];
    refetchIntervalInBackground?: boolean;
    refetchOnWindowFocus?: boolean | "always";
  } = {},
) {
  const { client, state, generation } = useRpcSession();
  const enabled = (opts.enabled ?? true) && state === "ready";
  // An interval query is a display poll: it stops while the user cannot see this window.
  // `refetchIntervalInBackground: true` leaves the hidden behaviour to the caller.
  const polls =
    opts.refetchInterval !== undefined && opts.refetchInterval !== false && !opts.refetchIntervalInBackground;
  const paused = !usePageVisible(polls);
  const qc = useQueryClient();
  const keyHash = hashKey([method, params]);
  // A shown window does not wait one interval for fresh numbers. Observers of one key share the
  // request. The client refetches: reading the result here would end React Query's "no property
  // read, so every change renders" default for callers that read it after render.
  const wasPaused = useRef(paused);
  useEffect(() => {
    if (!polls) {
      wasPaused.current = false;
      return;
    }
    if (paused) {
      wasPaused.current = true;
      return;
    }
    if (wasPaused.current) {
      wasPaused.current = false;
      if (enabled) {
        void qc.refetchQueries(
          { predicate: (query) => query.queryHash === keyHash, type: "active" },
          { cancelRefetch: false },
        );
      }
    }
  }, [polls, paused, enabled, qc, keyHash]);
  return useQuery<Methods[M]["result"], RpcError>({
    queryKey: [method, params],
    enabled,
    // Local RPC readiness is independent of the browser's internet connection.
    networkMode: "always",
    retry: false,
    ...(opts.staleTime === undefined ? {} : { staleTime: opts.staleTime }),
    ...(opts.refetchOnMount === undefined ? {} : { refetchOnMount: opts.refetchOnMount }),
    refetchInterval: paused ? false : opts.refetchInterval,
    refetchIntervalInBackground: opts.refetchIntervalInBackground,
    ...(opts.refetchOnWindowFocus === undefined ? {} : { refetchOnWindowFocus: opts.refetchOnWindowFocus }),
    meta: { generation },
    // An overview's `readMs` and `unavailable` change while its revision stays.
    structuralSharing:
      method === "terminal.list"
        ? shareTerminalLive
        : method === "runtime.list" || method === "runtime.overview"
          ? shareRuntimeList
          : shareByRevision,
    queryFn: ({ signal }) =>
      method === "agents.list"
        ? (readAgentList(client, params as Methods["agents.list"]["params"], signal) as Promise<Methods[M]["result"]>)
        : method === "terminal.list"
          ? (readTerminalList(client, params as Methods["terminal.list"]["params"], signal) as Promise<
              Methods[M]["result"]
            >)
          : method === "runtime.list"
            ? (readRuntimeList(client, params as Methods["runtime.list"]["params"], signal) as Promise<
                Methods[M]["result"]
              >)
            : method === "runtime.overview"
              ? (readOverview(client, params as Methods["runtime.overview"]["params"], signal) as Promise<
                  Methods[M]["result"]
                >)
              : method === "observe.problems"
                ? (readProblemPages(client, params as Methods["observe.problems"]["params"], signal) as Promise<
                    Methods[M]["result"]
                  >)
                : client.call(method, params, { signal }),
  });
}
export function useRpcMutation<M extends MutationMethod>(method: M) {
  const client = useRpc();
  type Params = Methods[M]["params"];
  type Operation = {
    key: string;
    id: string;
    method: M;
    client: RpcClient;
    daemonId?: string;
    ambiguous: boolean;
  };
  // Only the latest ambiguous invocation can be retried by submitting identical
  // params. reset() declares a new user intent, even when its params are identical.
  // Closing/unmounting discards this identity; server dedupe is not durable across
  // daemon restarts, so a new daemon always starts a fresh request.
  const unresolved = useRef<Operation | null>(null);
  const invocations = useRef(new WeakMap<Params, Operation>());
  useEffect(
    () => () => {
      unresolved.current = null;
    },
    [],
  );
  const prepare = (params: Params): Params => {
    const key = hashKey([method, params]);
    const previous = unresolved.current;
    const retry =
      previous?.ambiguous &&
      previous.key === key &&
      previous.client === client &&
      previous.daemonId === client.daemonId;
    const operation: Operation = {
      key,
      id: retry ? previous.id : crypto.randomUUID(),
      method,
      client,
      daemonId: client.daemonId,
      ambiguous: false,
    };
    // Snapshot at invocation, before TanStack schedules mutationFn. Both callback
    // variables and wire params use this copy, never the mutable caller reference.
    // Canonical JSON also matches the daemon's raw-JSON deduplication comparison.
    const snapshot = JSON.parse(key)[1] as Params;
    invocations.current.set(snapshot, operation);
    unresolved.current = operation;
    return snapshot;
  };
  const mutation = useMutation<Methods[M]["result"], RpcError, Params>({
    // Never queue local side effects for a later browser-online event.
    networkMode: "always",
    mutationFn: async (params) => {
      const operation = invocations.current.get(params)!;
      try {
        const result = await operation.client.call(operation.method, params, { clientRequestId: operation.id });
        if (unresolved.current === operation) unresolved.current = null;
        return result;
      } catch (error) {
        if (unresolved.current === operation) {
          if (error instanceof RpcError && error.code === "connection_lost") operation.ambiguous = true;
          else unresolved.current = null;
        }
        throw error;
      } finally {
        invocations.current.delete(params);
      }
    },
    retry: false,
  });
  return {
    ...mutation,
    mutate: (params: Params, options?: Parameters<typeof mutation.mutate>[1]) =>
      mutation.mutate(prepare(params), options),
    mutateAsync: (params: Params, options?: Parameters<typeof mutation.mutateAsync>[1]) =>
      mutation.mutateAsync(prepare(params), options),
    reset: () => {
      unresolved.current = null;
      mutation.reset();
    },
  };
}
export function confirmPolicy(method: keyof Methods) {
  return METHOD_INFO[method].confirm;
}

type PacedKey = { key: QueryKey; hash: string; pacer: Pacer; holders: number };
const pacedKeys = new WeakMap<QueryClient, Map<string, PacedKey>>();

/** One pacer for each key, shared by every subscription that gives it. */
function holdPacedKey(qc: QueryClient, key: QueryKey): PacedKey {
  const held = pacedKeys.get(qc) ?? new Map<string, PacedKey>();
  pacedKeys.set(qc, held);
  const hash = hashKey(key);
  let entry = held.get(hash);
  if (!entry) {
    const filters = { queryKey: key, type: "active" as const };
    let urgent = false;
    const inner = pacer(async () => {
      const immediately = urgent;
      urgent = false;
      // refetchQueries joins a read that is already running (a first read, an interval), and
      // that one began before this change: ask for one more after it.
      const joined = qc.isFetching(filters) > 0;
      // A read that ends clears the mark of a change it did not see, and a key that stops reading
      // before then is left out of the refetch below: mark it again, so that it reads when enabled.
      void qc.invalidateQueries({ queryKey: key, refetchType: "none" });
      await qc.refetchQueries(filters, { cancelRefetch: false });
      if (joined) immediately ? inner.now() : inner.changed();
    });
    const shared: Pacer = {
      changed: inner.changed,
      now: () => {
        urgent = true;
        inner.now();
      },
      stop: inner.stop,
    };
    entry = { key, hash, pacer: shared, holders: 0 };
    held.set(hash, entry);
  }
  entry.holders++;
  return entry;
}

function releasePacedKey(qc: QueryClient, entry: PacedKey) {
  if (--entry.holders) return;
  entry.pacer.stop();
  pacedKeys.get(qc)?.delete(entry.hash);
}

/** `rev` is null when changes may have been missed. */
function readPaced(qc: QueryClient, entries: Iterable<PacedKey>, rev: string | null) {
  for (const { key, pacer } of new Set(entries)) {
    const older =
      rev === null ||
      qc
        .getQueryCache()
        .findAll({ queryKey: key })
        .some((query) => {
          const cached = revOf(query.state.data);
          return cached === undefined || compareRev(cached, rev) < 0;
        });
    if (!older) continue;
    // A query that is not reading now stays stale until it does; nothing is cancelled.
    void qc.invalidateQueries({ queryKey: key, refetchType: "none" });
    if (rev === null) pacer.now();
    else pacer.changed();
  }
}

/** The pacers of the paced keys under `prefix`, for reading again without an event. */
export function pacersOf(qc: QueryClient, prefix: QueryKey): readonly Pacer[] {
  return [...(pacedKeys.get(qc)?.values() ?? [])]
    .filter((entry) => partialMatchKey(entry.key, prefix))
    .map((entry) => entry.pacer);
}

type Member = {
  keys: readonly QueryKey[];
  paced: readonly PacedKey[];
  accepts(payload: unknown): boolean;
};
type SharedTopic = {
  client: RpcClient;
  topic: keyof Topics;
  members: Set<Member>;
  acknowledged?: number;
  unsubscribe?: () => void;
};
const subscriptions = new WeakMap<QueryClient, Set<SharedTopic>>();

/** `paced` keys are only marked stale, then read again by their `Pacer`: at most once a second, never cancelled. */
export function useTopicInvalidation<T extends keyof Topics>(
  topic: T,
  keys: readonly QueryKey[],
  options: { paced?: boolean } | ((payload: Topics[T]) => boolean) = {},
): void {
  const when = typeof options === "function" ? options : undefined;
  const filter = useRef(when);
  useLayoutEffect(() => {
    filter.current = when;
  });
  const session = useRpcSession();
  const qc = useQueryClient();
  const keyHash = hashKey(keys);
  const paced = typeof options !== "function" && !!options.paced;
  // biome-ignore lint/correctness/useExhaustiveDependencies: Match React Query key identity, including reordered fields. The session has a live restoring getter.
  useEffect(() => {
    const { client } = session;
    const member: Member = {
      keys: paced ? [] : keys,
      paced: paced ? keys.map((key) => holdPacedKey(qc, key)) : [],
      accepts: (payload) => filter.current?.(payload as Topics[T]) !== false,
    };
    const release = () => {
      for (const entry of member.paced) releasePacedKey(qc, entry);
    };
    // Every terminal observer watches the same whole list. A joining pane or a first ACK
    // must not restart that read. Explicit resync, retry and reconnect still refresh it.
    const terminal = topic === "terminal.changed";
    if (!terminal && topic !== "runtime.changed" && topic !== "observe.problems.changed" && topic !== "notes.changed") {
      const off = client.subscribe(
        topic,
        (rev, payload) => {
          if (!member.accepts(payload)) return;
          void invalidateIfNewer(qc, member.keys, rev);
          readPaced(qc, member.paced, rev);
        },
        () => {
          if (session.restoring) return;
          void invalidateIfNewer(qc, member.keys, null);
          readPaced(qc, member.paced, null);
        },
      );
      return () => {
        off();
        release();
      };
    }

    // Keep the server queue alive until the last observer leaves. A second
    // subscription's ACK could overtake a change queued only on the first.
    const topics = subscriptions.get(qc) ?? new Set<SharedTopic>();
    const current = [...topics].find((entry) => entry.client === client && entry.topic === topic);
    const shared: SharedTopic = current ?? { client, topic, members: new Set() };
    const allKeys = () => [...shared.members].flatMap((member) => member.keys);
    const allPaced = () => [...shared.members].flatMap((member) => member.paced);
    const registered = !terminal && current && current.acknowledged === client.welcomeCount && client.state === "ready";
    const covered = registered ? allKeys() : undefined;
    const coveredPaced = registered ? new Set(allPaced()) : undefined;
    shared.members.add(member);
    if (!current) {
      topics.add(shared);
      subscriptions.set(qc, topics);
      // An in-process transport can ACK synchronously, so membership must already be visible.
      let lastRev: string | undefined;
      let previous: readonly QueryKey[] = [];
      shared.unsubscribe = client.subscribe(
        topic,
        (rev, payload) => {
          const live = [...shared.members].flatMap((member) => (member.accepts(payload) ? member.keys : []));
          const repeated = shared.acknowledged === client.welcomeCount && rev === lastRev;
          lastRev = rev;
          void invalidateIfNewer(qc, live, rev, repeated ? previous : []);
          previous = live;
          readPaced(qc, allPaced(), rev);
        },
        () => {
          shared.acknowledged = client.welcomeCount;
          lastRev = undefined;
          if (session.restoring) return;
          void invalidateIfNewer(qc, allKeys(), null);
          readPaced(qc, allPaced(), null);
        },
        { resyncOnSubscribe: !terminal },
      );
    } else if (covered && !session.restoring) {
      void invalidateIfNewer(qc, member.keys, null, covered);
      // A fetch under way for a key that joins began under this registration (a key that is left
      // cancels its own), so later changes arrive as events and one more read would be the same.
      const unread = member.paced.filter(
        (entry) => !coveredPaced?.has(entry) && !qc.isFetching({ queryKey: entry.key, type: "active" }),
      );
      readPaced(qc, unread, null);
    }
    return () => {
      shared.members.delete(member);
      if (!shared.members.size) {
        topics.delete(shared);
        shared.unsubscribe?.();
      }
      release();
    };
  }, [session.client, qc, topic, keyHash, paced]);
}
