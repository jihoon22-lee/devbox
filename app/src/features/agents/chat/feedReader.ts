import { type RpcClient, RpcError } from "../../../rpc/client";
import type { ChatConversation, LiveText, Methods, TimelineChanged, TimelineItem } from "../../../rpc/gen/rpc";
import { drawPieces } from "./drawPieces";
import { deliver, finish, forget, type Store, takeState, type Waiting } from "./feedStore";
import { cursors, restored } from "./resume";
import { returnReads } from "./returnReads";
import { around, empty, keeping, type Timeline, withChanges, withLive, withNewer, withOlder } from "./timeline";

/** Rows kept while the reader follows the end, and while the reader is elsewhere. */
const FOLLOWING = 300;
const LOOKING = 1000;
/** A row farther than this is read by a window of its own, not by reading on. */
const NEAR = 300;
const PAGE = 100;
/** Changes of more pages than this are not read on: the rows are read anew. */
const CHANGE_PAGES = 5;

export type ClosedFile = { position: number; turn: string };

type Params = Omit<Methods["agents.timeline"]["params"], "id">;
type Job = { work(): Promise<void>; resolve(done: boolean): void };

const asError = (error: unknown) => (error instanceof RpcError ? error : new RpcError("internal"));
/** A read that ended with its connection or subscription. It is made again. */
const lost = (error: RpcError) => error.code === "connection_lost" || error.code === "cancelled";

/**
 * Reads and follows one conversation until `close`. The rows are read one request at a time, what
 * the reader asked for first; the state around them is read beside that, also one at a time.
 */
export function follow(client: RpcClient, store: Store, publish: () => void, onFiles: (files: ClosedFile[]) => void) {
  let closed = false;
  const urgent: Job[] = [];
  const waiting: Job[] = [];
  let reading = false;
  /** Pieces that wait to be drawn, or for the answer that is being read. */
  let live: LiveText[] = [];
  let cancelDraw = () => {};
  let noticed = 0;
  let changesQueued = false;
  /** The changes are to be read also without a notice. */
  let forced = false;
  /** Jobs the reader asked for that are queued or running. */
  let wanted = 0;
  let olderQueued = false;
  let newerQueued = false;
  /** Syncs asked for, and how many of them a successful one has covered. */
  let asked = 0;
  let covered = 0;
  /** Rows of before: the first read of changes tells whether too much happened since. */
  let returning = store.loaded && store.timeline.items.length > 0;
  let stateReading = false;
  let stateAgain = false;
  /** No state was read since the subscription was acknowledged. */
  let fresh = false;
  let subscribed = false;
  let pending: ReturnType<typeof returnReads>;
  let approved: ReturnType<typeof returnReads>;
  /** Those who wait for a state that is asked for after `after`. */
  let restating: { after: number; resolve(read: boolean): void }[] = [];
  /** The highest `head` the state was asked for, so that one is asked for once. */
  let askedHead = 0;

  const trim = () => {
    store.timeline = around(store.timeline, store.at, store.at === "end" ? FOLLOWING : LOOKING);
  };
  const join = () => {
    if (!live.length) return;
    const { next, missed } = withLive(store.timeline, live);
    live = [];
    store.timeline = next;
    for (const position of missed) void reread(position);
  };
  const pump = async () => {
    if (reading) return;
    reading = true;
    for (let job = urgent.shift() ?? waiting.shift(); job; job = urgent.shift() ?? waiting.shift()) {
      let done = false;
      try {
        await job.work();
        done = !closed;
      } catch (error) {
        const failed = asError(error);
        // A lost connection is read again when the subscription is back.
        if (!closed && !lost(failed)) store.readError = failed;
      }
      if (!closed) {
        join();
        trim();
        publish();
      }
      job.resolve(done);
    }
    reading = false;
  };
  const run = (work: () => Promise<void>, byReader = false) =>
    new Promise<boolean>((resolve) => {
      if (closed) return resolve(false);
      if (byReader) wanted++;
      (byReader ? urgent : waiting).push({
        work,
        resolve: (done) => {
          if (byReader) wanted--;
          resolve(done);
        },
      });
      void pump();
    });

  const read = async (params: Params) => {
    const resume = params.afterChange === store.timeline.change ? cursors(store.timeline.items) : [];
    const request = { id: store.id, ...params };
    const raw = await (
      approved?.rows(params.afterChange) ??
      client.call("agents.timeline", resume.length ? { ...request, resume } : request)
    ).catch((error) => {
      // A retained tab may reconnect to a previous build which rejects
      // the optional field before reading a single row.
      if (resume.length && error instanceof RpcError && error.code === "invalid_params") return;
      throw error;
    });
    if (closed) throw new RpcError("cancelled");
    let page = raw && restored(raw, store.timeline.items, resume);
    if (!page && resume.length) page = restored(await client.call("agents.timeline", request), [], []);
    if (!page) throw new RpcError("internal");
    // Ends the job: nothing of a late answer may be taken.
    if (closed) throw new RpcError("cancelled");
    // A page of changes is not in the order of the places.
    for (const { position } of page.items) store.last = Math.max(store.last, position);
    deliver(
      store,
      page.items.flatMap(({ body }) => (body.kind === "user" && body.instruction ? [body.instruction] : [])),
    );
    return page;
  };
  /** Puts another window in place of the held one. */
  const replace = (next: Timeline) => {
    // A first window that is not the whole conversation may lack the row of what was listed before it.
    const skipped = (!store.loaded || next.change > store.timeline.change) && (next.more || next.newer);
    store.timeline = keeping(store.timeline, next);
    store.loaded = true;
    if (skipped) forget(store);
  };
  const latest = async () => {
    const page = await read({});
    replace({ ...withOlder(empty, page), change: page.change });
  };
  /** `undefined`: the database went back to an earlier state, and the last page was read instead. */
  const answer = async (params: Params, held = store.timeline.change) => {
    const page = await read(params);
    if (page.change >= held) return page;
    // What was seen belongs to the later state.
    store.delivered = new Set();
    forget(store);
    store.last = 0;
    store.at = "end";
    await latest();
    forget(store);
    return undefined;
  };
  const holds = (position: number) => store.timeline.items.some((item) => item.position === position);
  /** Replaces the window with one around `position`. False: no such row, and nothing is replaced. */
  const far = async (position: number): Promise<boolean> => {
    const before = position + PAGE / 2 + 1;
    let page = await answer({ before, limit: PAGE });
    if (!page) return holds(position);
    const { change } = page;
    const newer = (page.items.at(-1)?.position ?? 0) >= before - 1;
    let items: TimelineItem[] = page.items;
    // A page is cut at its size and keeps the rows next to `before`.
    while (page.more && (items[0]?.position ?? 0) > position) {
      page = await answer({ before: items[0]!.position, limit: PAGE });
      if (!page) return holds(position);
      if (!page.items.length) break;
      items = [...page.items, ...items];
    }
    if (!items.some((item) => item.position === position)) return false;
    replace({ items, change, more: page.more, newer });
    return true;
  };
  const restart = async () => {
    forget(store);
    if (store.at === "end" || !(await far(store.at))) await latest();
    // What was asked while this was read may be older than the rows.
    forget(store);
  };
  // A reader looking back may never hold the new row. Announce it before trimming the page.
  const reportFiles = (items: TimelineItem[]) => {
    const files: ClosedFile[] = [];
    for (const { position, turn, open, body } of items) {
      if (!open && turn !== null && body.kind === "files") files.push({ position, turn });
    }
    if (files.length) onFiles(files);
  };
  const newest = async (checked?: Set<number>) => {
    if (!store.timeline.items.length) return latest();
    // Taken when whole: rows come in the order of their changes, not of their places, so a part
    // of the pages would show a gap.
    let next = store.timeline;
    for (let pages = 1; ; pages++) {
      const afterChange = next.change;
      const page = await answer({ afterChange, limit: 200 }, afterChange);
      if (!page) return;
      if (checked) for (const row of page.items) checked.add(row.position);
      reportFiles(page.items);
      next = withChanges(next, page);
      if (!page.more || page.change <= afterChange) break;
      if (returning || pages === CHANGE_PAGES) return restart();
    }
    store.timeline = next;
  };
  // Only this, or a whole sync, says that the newest rows are here again.
  const changes = async (checked?: Set<number>) => {
    const number = ++store.started;
    await newest(checked);
    returning = false;
    finish(store, number);
    store.readError = null;
  };
  const again = async (position: number) => {
    const page = await answer({ before: position + 1, limit: 1 });
    // A row that is gone is answered with the one before it.
    const item = page?.items.find((row) => row.position === position);
    if (item) {
      reportFiles([item]);
      store.timeline = withChanges(store.timeline, { items: [item], change: store.timeline.change, more: false });
    }
  };
  const queueReread = (position: number) => {
    let answered: Waiting | undefined;
    void run(async () => {
      const wait = store.rereads.get(position);
      if (!wait) return;
      // It stays listed until it is answered, so that the next subscription reads it.
      wait.out = true;
      const settle = () => {
        if (store.rereads.get(position) === wait) store.rereads.delete(position);
        answered = wait;
      };
      try {
        if (holds(position)) await again(position);
      } catch (error) {
        const failed = asError(error);
        if (!lost(failed)) {
          settle();
          store.unread = failed;
        }
        throw failed;
      }
      settle();
      if (store.unread && store.readError === store.unread) store.readError = null;
      // Resolved after the job has published what it read.
    }).then((read) => answered?.resolve(read));
  };
  const reread = (position: number): Promise<boolean> => {
    let wait = store.rereads.get(position);
    // A read that is out may answer with what was there before this was asked.
    if (!wait || wait.out) {
      let resolve: Waiting["resolve"] = () => {};
      const done = new Promise<boolean>((settle) => {
        resolve = settle;
      });
      if (wait) void done.then(wait.resolve);
      wait = { done, resolve, out: false };
      store.rereads.set(position, wait);
    }
    // Queued also for a listed one: the job that was to read it may be gone.
    queueReread(position);
    return wait.done;
  };
  const older = async () => {
    const first = store.timeline.items[0];
    if (!first) return latest();
    if (!store.timeline.more) return;
    const page = await answer({ before: first.position, limit: PAGE });
    if (page) store.timeline = withOlder(store.timeline, page);
  };
  const newer = async () => {
    const last = store.timeline.items.at(-1);
    if (!last) return latest();
    if (!store.timeline.newer) return;
    const before = last.position + PAGE + 1;
    let page = await answer({ before, limit: PAGE });
    if (!page) return;
    const end = (page.items.at(-1)?.position ?? 0) < before - 1;
    let items = page.items;
    // Cut at its size, the page may not reach back to the held rows.
    while ((items[0]?.position ?? 0) > last.position + 1) {
      page = await answer({ before: items[0]!.position, limit: PAGE });
      if (!page?.items.length) return;
      items = [...page.items, ...items];
    }
    store.timeline = withNewer(store.timeline, items, end);
  };

  // A page of changes also confirms resumable open rows. Cards, omitted
  // rows and old daemons still require an authoritative single-row read.
  const catchUp = async () => {
    // One asked for while this one reads is not settled by it.
    const settles = asked;
    const open = store.timeline.items.filter((item) => item.open);
    const checked = new Set<number>();
    await changes(checked);
    for (const row of open)
      if (!checked.has(row.position) && store.timeline.items.includes(row)) await again(row.position);
    covered = settles;
  };
  const sync = () => {
    live = [];
    noticed = 0;
    asked++;
    void run(catchUp);
    for (const position of store.rereads.keys()) queueReread(position);
  };
  const queueChanges = () => {
    if (changesQueued) return;
    changesQueued = true;
    void run(async () => {
      changesQueued = false;
      const anyway = forced;
      forced = false;
      if (asked > covered) await catchUp();
      else if (anyway || noticed > store.timeline.change) await changes();
    });
  };
  const check = () => {
    forced = true;
    queueChanges();
  };

  const readState = async () => {
    if (stateReading) {
      stateAgain = true;
      return;
    }
    stateReading = true;
    do {
      stateAgain = false;
      const number = ++store.asks;
      let answered = 0;
      const first = fresh;
      try {
        const offer = !restating.length && approved?.state(number);
        const early = offer ? await offer : undefined;
        if (closed) return;
        const next = early ?? (await client.call("agents.conversation", { id: store.id }));
        if (closed) return;
        // An accepted answer may have ended it while this one was out.
        const anyHead = first && fresh;
        if (first) fresh = false;
        store.stateError = null;
        if (takeState(store, next, number, anyHead)) check();
        answered = number;
      } catch (error) {
        if (closed) return;
        const failed = asError(error);
        if (!lost(failed)) store.stateError = failed;
      }
      publish();
      for (const each of restating) if (each.after < answered) each.resolve(true);
      restating = restating.filter((each) => each.after >= answered);
    } while (stateAgain);
    stateReading = false;
  };

  const draw = () => {
    if (reading) return;
    join();
    publish();
  };
  const notice = (changed: TimelineChanged) => {
    if (changed.id !== store.id) return;
    if (changed.head > Math.max(askedHead, store.conversation?.head ?? 0)) {
      askedHead = changed.head;
      void readState();
    }
    if (asked > covered || changed.change > store.timeline.change) {
      noticed = Math.max(noticed, changed.change);
      queueChanges();
    }
    if (!changed.live.length) return;
    live.push(...changed.live);
    cancelDraw = drawPieces(draw);
  };
  const registered = (initial = false) => {
    approved = initial ? pending : undefined;
    if (!initial) pending?.cancel();
    pending = undefined;
    askedHead = 0;
    subscribed = true;
    fresh = true;
    void readState();
    sync();
    // Only the reads issued synchronously by this ACK may take the offers.
    approved = undefined;
  };
  const unsubscribe = client.subscribe(
    "agents.timeline_changed",
    (_rev, changed) => notice(changed),
    () => registered(),
    { resyncOnSubscribe: true, onFirstAck: () => registered(true) },
  );
  if (returning && !subscribed && client.state === "ready") pending = returnReads(client, store);

  return {
    reread,
    check,
    restate: () =>
      new Promise<boolean>((resolve) => {
        restating.push({ after: store.asks, resolve });
        // Read by the subscription otherwise, also after a lost connection.
        if (subscribed) void readState();
      }),
    retry() {
      sync();
      void readState();
    },
    loadOlder() {
      if (olderQueued) return;
      olderQueued = true;
      void run(older, true).finally(() => {
        olderQueued = false;
      });
    },
    loadNewer() {
      if (newerQueued) return;
      newerQueued = true;
      void run(newer, true).finally(() => {
        newerQueued = false;
      });
    },
    async toEnd() {
      // Judged in its turn: what is read ahead of it may move the window.
      await run(async () => {
        if (!store.loaded || store.timeline.newer) await latest();
        store.at = "end";
      }, true);
    },
    async show(position: number) {
      let found = false;
      await run(async () => {
        if (!store.loaded) await latest();
        let caughtUp = false;
        for (;;) {
          if (holds(position)) {
            // Before the rows are trimmed, which would let the shown one go.
            store.at = position;
            found = true;
            return;
          }
          const { items, more, newer: behind } = store.timeline;
          const first = items[0]?.position;
          const last = items.at(-1)?.position;
          if (first !== undefined && position < first) {
            if (!more) return;
            if (first - position > NEAR) {
              if (!(await far(position))) return;
              continue;
            }
            await older();
          } else if (behind && last !== undefined && position - last <= NEAR) await newer();
          else if (behind && (await far(position))) continue;
          else {
            // A place can be told before its row has arrived.
            if (caughtUp) return;
            caughtUp = true;
            await changes();
            continue;
          }
          // Nothing came: there is nothing more to look through.
          const next = store.timeline.items;
          if (next[0]?.position === first && next.at(-1)?.position === last) return;
        }
      }, true);
      return found && !closed;
    },
    /** Nothing the reader asked for is on its way. */
    idle: () => !wanted,
    /** A configure answer: it counts as asked now. */
    accept(next: ChatConversation) {
      // Once one is taken, an answer asked before it must not put the state back.
      if (next.id === store.id && next.head >= (store.conversation?.head ?? 0)) fresh = false;
      if (takeState(store, next, ++store.asks)) check();
      publish();
    },
    close() {
      closed = true;
      pending?.cancel();
      cancelDraw();
      unsubscribe();
      for (const job of [...urgent.splice(0), ...waiting.splice(0), ...restating.splice(0)]) job.resolve(false);
    },
  };
}
