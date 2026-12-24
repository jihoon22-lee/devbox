import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";
import { type RpcClient, RpcError } from "../../../rpc/client";
import type { ChatConversation, LiveText, Methods, TimelineChanged, TimelineItem } from "../../../rpc/gen/rpc";
import { invalidateIfNewer, useRpcQuery, useTopicInvalidation } from "../../../rpc/query";
import { useRpc } from "../../../rpc/RpcProvider";
import { usePageVisible } from "../../../shell/visibility";
import { empty, type Timeline, trimmed, withChanges, withLive, withOlder } from "./timeline";

/** Rows kept while the reader follows the end. */
const KEEP = 300;

export interface ChatView {
  items: TimelineItem[];
  hasOlder: boolean;
  loadOlder(): void;
  /** Reads older rows until the row at `position` is in `items`. False: there is no such row. */
  load(position: number): Promise<boolean>;
  /** Reads that one row again, if it is held. True once the answer is in `items`, false: not read. */
  reread(position: number): Promise<boolean>;
  conversation?: ChatConversation;
  /**
   * What became of an instruction that is not in `conversation.queue.items`. The state and the rows
   * are read apart, so not being listed does not yet mean it was taken back. `reading`: wait.
   * `unsure`: this window never saw it listed, so it cannot tell.
   */
  gone(instruction: string): "sent" | "notSent" | "reading" | "unsure";
  loading: boolean;
  error: RpcError | null;
  retry(): void;
}

/** What is held of one conversation. It outlives a hidden window, not another task. */
type Store = {
  id: string;
  timeline: Timeline;
  loaded: boolean;
  error: RpcError | null;
  /** Instructions seen as a row, also rows let go since, and instructions seen in the queue. */
  sent: Set<string>;
  queued: Set<string>;
  /** By instruction that left the queue, the reads of changes started by then. */
  dropped: Map<string, number>;
  /** Reads of changes started, and the number of the last one that succeeded. */
  started: number;
  finished: number;
};
const blank = (id: string): Store => ({
  id,
  timeline: empty,
  loaded: false,
  error: null,
  sent: new Set(),
  queued: new Set(),
  dropped: new Map(),
  started: 0,
  finished: 0,
});

type Params = Omit<Methods["agents.timeline"]["params"], "id">;

/** Reads and follows one conversation while the window shows it. Every read goes through one queue. */
function follow(
  client: RpcClient,
  store: Store,
  atEnd: { readonly current: boolean },
  on: { publish(): void; acknowledged(): void; head(head: number): void },
) {
  let closed = false;
  let queue: Promise<unknown> = Promise.resolve();
  let reading = false;
  /** Pieces that wait for the next frame, or for the answer that is being read. */
  let live: LiveText[] = [];
  let frame = 0;
  let noticed = 0;
  let changesQueued = false;
  let olderQueued = false;
  /** Running `load`s. Trimming would drop the rows they are reading towards. */
  let loading = 0;
  const rereads = new Set<number>();
  /** Syncs asked for, and how many of them a successful one has covered. */
  let asked = 0;
  let covered = 0;

  const trim = () => {
    if (!loading && atEnd.current) store.timeline = trimmed(store.timeline, KEEP, "older");
  };
  const join = () => {
    if (!live.length) return;
    const { next, missed } = withLive(store.timeline, live);
    live = [];
    if (next !== store.timeline) {
      store.timeline = next;
      trim();
    }
    for (const position of missed) reread(position);
  };
  const run = (job: () => Promise<void>): Promise<boolean> => {
    const result = queue.then(async () => {
      if (closed) return false;
      reading = true;
      try {
        await job();
        return !closed;
      } catch (error) {
        const failed = error instanceof RpcError ? error : new RpcError("internal");
        // A lost connection is read again when the subscription is back.
        if (!closed && failed.code !== "connection_lost") store.error = failed;
        return false;
      } finally {
        reading = false;
        if (!closed) {
          join();
          on.publish();
        }
      }
    });
    queue = result;
    return result;
  };

  const read = async (params: Params) => {
    const page = await client.call("agents.timeline", { id: store.id, ...params });
    // Ends the job: nothing of a late answer may be taken.
    if (closed) throw new RpcError("cancelled");
    for (const { body } of page.items) if (body.kind === "user" && body.instruction) store.sent.add(body.instruction);
    return page;
  };
  const latest = async () => {
    const page = await read({});
    store.timeline = { ...withOlder(empty, page), change: page.change };
    store.loaded = true;
  };
  /** `undefined`: the database went back to an earlier state, and the last page was read instead. */
  const answer = async (params: Params, held = store.timeline.change) => {
    const page = await read(params);
    if (page.change >= held) return page;
    // What was seen belongs to the later state.
    for (const seen of [store.sent, store.queued, store.dropped]) seen.clear();
    await latest();
    return undefined;
  };
  const newer = async () => {
    if (!store.timeline.items.length) return latest();
    // Taken when whole: rows come in the order of their changes, not of their places, so a part
    // of the pages would show a gap.
    let next = store.timeline;
    for (;;) {
      const afterChange = next.change;
      const page = await answer({ afterChange, limit: 200 }, afterChange);
      if (!page) return;
      next = withChanges(next, page);
      if (!page.more || page.change <= afterChange) break;
    }
    store.timeline = next;
    trim();
  };
  // Only this, or a whole sync, says that the newest rows are here again.
  const changes = async () => {
    const number = ++store.started;
    await newer();
    store.finished = number;
    store.error = null;
  };
  const again = async (position: number) => {
    const page = await answer({ before: position + 1, limit: 1 });
    // A row that is gone is answered with the one before it.
    const item = page?.items.find((row) => row.position === position);
    if (item)
      store.timeline = withChanges(store.timeline, { items: [item], change: store.timeline.change, more: false });
  };
  /** The error of the last read of one row for a card: its next good read takes it back. */
  let unread: RpcError | undefined;
  const holds = (position: number) => store.timeline.items.some((item) => item.position === position);
  const reread = (position: number) => {
    if (rereads.has(position)) return;
    rereads.add(position);
    void run(async () => {
      rereads.delete(position);
      if (holds(position)) await again(position);
    });
  };
  const older = async () => {
    const first = store.timeline.items[0];
    if (!first) return latest();
    if (!store.timeline.more) return;
    const page = await answer({ before: first.position, limit: 100 });
    if (page) store.timeline = withOlder(store.timeline, page);
  };

  // What was missed while away, then each open row once more, because a restarted daemon numbers
  // the pieces of text again.
  const catchUp = async () => {
    // One asked for while this one reads is not settled by it.
    const settles = asked;
    const open = store.timeline.items.filter((item) => item.open);
    await changes();
    // A row the answer replaced, or that was let go, is not the same object any more.
    for (const row of open) if (store.timeline.items.includes(row)) await again(row.position);
    covered = settles;
  };
  // On every acknowledgement.
  const sync = () => {
    live = [];
    noticed = 0;
    asked++;
    void run(catchUp);
  };
  const notice = (changed: TimelineChanged) => {
    if (changed.id !== store.id) return;
    on.head(changed.head);
    if (asked > covered || changed.change > store.timeline.change) {
      noticed = Math.max(noticed, changed.change);
      if (!changesQueued) {
        changesQueued = true;
        void run(async () => {
          changesQueued = false;
          if (asked > covered) await catchUp();
          else if (noticed > store.timeline.change) await changes();
        });
      }
    }
    if (!changed.live.length) return;
    live.push(...changed.live);
    frame ||= requestAnimationFrame(() => {
      frame = 0;
      if (reading) return;
      join();
      on.publish();
    });
  };
  const unsubscribe = client.subscribe(
    "agents.timeline_changed",
    (_rev, changed) => notice(changed),
    () => {
      on.acknowledged();
      sync();
    },
    { resyncOnSubscribe: true },
  );

  return {
    sync,
    reread: (position: number) =>
      run(async () => {
        try {
          if (holds(position)) await again(position);
        } catch (error) {
          unread = error instanceof RpcError ? error : new RpcError("internal");
          throw unread;
        }
        if (unread && store.error === unread) store.error = null;
      }),
    /** Reads the changes without a notice. */
    check: () => void run(asked > covered ? catchUp : changes),
    loadOlder() {
      if (olderQueued) return;
      olderQueued = true;
      void run(older).finally(() => {
        olderQueued = false;
      });
    },
    async load(position: number) {
      loading++;
      let caughtUp = false;
      try {
        while (!closed) {
          if (holds(position)) return true;
          const { items, more } = store.timeline;
          const first = items[0]?.position;
          const last = items.at(-1)?.position;
          // A place can be told before its row has arrived.
          if (last !== undefined && position > last) {
            if (caughtUp || !(await run(changes))) return false;
            caughtUp = true;
            continue;
          }
          if (first !== undefined && (!more || position > first)) return false;
          if (!(await run(older))) return false;
          const next = store.timeline.items[0]?.position;
          // Nothing came in front: there is nothing more to look through.
          if (next === undefined || (first !== undefined && next >= first)) return holds(position);
        }
        return false;
      } finally {
        loading--;
      }
    },
    close() {
      closed = true;
      cancelAnimationFrame(frame);
      unsubscribe();
    },
  };
}

export function useChat(id: string, atEnd: { readonly current: boolean }): ChatView {
  const client = useRpc();
  const qc = useQueryClient();
  const visible = usePageVisible();
  const store = useRef(blank(id));
  const reader = useRef<ReturnType<typeof follow> | null>(null);
  // A copy: the reader changes the store in place.
  const [shown, setShown] = useState<Store>(() => ({ ...store.current }));
  // The state is read once the subscription is there, so no change falls between the two.
  const [acknowledged, setAcknowledged] = useState<string>();
  const key = ["agents.conversation", { id }] as const;
  const conversation = useRpcQuery("agents.conversation", { id }, { enabled: visible && acknowledged === id });
  useTopicInvalidation("agents.changed", [key]);
  /** The highest `head` the state was asked for, so that one is asked for once. */
  const asked = useRef(0);
  const head = useRef(0);
  head.current = conversation.data?.head ?? 0;

  useEffect(() => {
    if (!visible) return;
    if (store.current.id !== id) store.current = blank(id);
    const held = store.current;
    const refetch = () => void invalidateIfNewer(qc, [["agents.conversation", { id }]], null);
    const following = follow(client, held, atEnd, {
      publish: () =>
        setShown((before) =>
          before.id === held.id &&
          before.timeline === held.timeline &&
          before.loaded === held.loaded &&
          before.error === held.error &&
          // A read that brought nothing still settles what left the queue.
          (!held.dropped.size || before.finished === held.finished)
            ? before
            : { ...held },
        ),
      acknowledged: () => {
        asked.current = 0;
        setAcknowledged(id);
        refetch();
      },
      head: (next) => {
        if (next <= Math.max(asked.current, head.current)) return;
        asked.current = next;
        refetch();
      },
    });
    reader.current = following;
    return () => {
      following.close();
      reader.current = null;
    };
  }, [client, qc, id, visible, atEnd]);

  // A cached answer of before this window's time would name instructions whose rows it never read.
  const answered = conversation.isFetchedAfterMount ? conversation.data : undefined;
  useEffect(() => {
    const held = store.current;
    // `queue` is absent only in a partial answer.
    const items = answered?.id === held.id ? answered.queue?.items : undefined;
    if (!items) return;
    const listed = new Set(items.map((item) => item.id));
    let read = false;
    for (const instruction of held.queued) {
      if (listed.has(instruction) || held.dropped.has(instruction)) continue;
      held.dropped.set(instruction, held.started);
      read ||= !held.sent.has(instruction);
    }
    for (const instruction of listed) {
      held.queued.add(instruction);
      held.dropped.delete(instruction);
    }
    if (read) reader.current?.check();
  }, [answered]);

  const gone = useCallback(
    (instruction: string): ReturnType<ChatView["gone"]> => {
      const held = store.current;
      if (held.id !== id) return "unsure";
      if (held.sent.has(instruction)) return "sent";
      if (!held.queued.has(instruction)) return "unsure";
      const from = held.dropped.get(instruction);
      return from === undefined || held.finished <= from ? "reading" : "notSent";
    },
    [id],
  );
  const loadOlder = useCallback(() => reader.current?.loadOlder(), []);
  const load = useCallback((position: number) => reader.current?.load(position) ?? Promise.resolve(false), []);
  const reread = useCallback((position: number) => reader.current?.reread(position) ?? Promise.resolve(false), []);
  const { refetch } = conversation;
  const retry = useCallback(() => {
    reader.current?.sync();
    void refetch();
  }, [refetch]);

  // Until the effect of a new task runs, the state still holds the other one's rows.
  const view = shown.id === id ? shown : blank(id);
  // Read again when the subscription is back, like the timeline.
  const failed = conversation.error?.code === "connection_lost" ? null : conversation.error;
  const error = view.error ?? failed;
  return {
    items: view.timeline.items,
    hasOlder: view.timeline.more,
    loadOlder,
    load,
    reread,
    conversation: conversation.data,
    gone,
    loading: !view.loaded && !error,
    error,
    retry,
  };
}
