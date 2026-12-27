import type { RpcClient, RpcError } from "../../../rpc/client";
import type { ChatConversation, TimelineItem } from "../../../rpc/gen/rpc";
import { type ClosedFile, follow } from "./feedReader";
import { blank, gone, type Store, takeState } from "./feedStore";
import { around, type Timeline } from "./timeline";

/** Rows kept of a conversation nobody looks at, and how many conversations a window keeps. */
const AWAY = 300;
const KEPT = 8;

type What = number | "rows" | "conversation" | "status" | "delivered";

/** One conversation of this window. What did not change stays the same object. */
export interface Feed {
  readonly id: string;
  /** The same array while no row comes or goes. */
  positions(): readonly number[];
  row(position: number): TimelineItem | undefined;
  conversation(): ChatConversation | undefined;
  /** Whether there is more before and after the held rows. */
  edges(): { older: boolean; newer: boolean };
  status(): { loading: boolean; error: RpcError | null };
  /** The instructions of all `user` rows read, also rows let go since. */
  delivered(): ReadonlySet<string>;
  /**
   * What became of an instruction that is not in `conversation.queue.items`. Not being listed
   * does not mean it was taken back. `reading`: wait. `unsure`: it cannot be told.
   */
  gone(instruction: string): "sent" | "notSent" | "reading" | "unsure";
  /**
   * The request that carried `instruction` had no answer. `gone` says `reading` of it until the state and the rows
   * were read again, which this asks for.
   */
  missed(instruction: string): void;
  /** The place of the last answer. `undefined` also while the end is not held. */
  lastAnswer(): number | undefined;
  /** The last row the conversation is known to have, also while the end is not held. 0: none. */
  last(): number;
  /** The held rows that are open. The same array while they are the same. */
  open(): readonly number[];
  /** A number stands for the row at that place. All that is said of the rows together is told as `rows`. */
  subscribe(what: What, run: () => void): () => void;
  /** Closed edits from changes, even outside the retained window. */
  onFiles(run: (files: ClosedFile[]) => void): () => void;
  loadOlder(): void;
  loadNewer(): void;
  retry(): void;
  /** Holds the end of the conversation. */
  toEnd(): Promise<void>;
  /** Reads until the row at `position` is held. False: there is no such row, or the task changed. */
  show(position: number): Promise<boolean>;
  /**
   * Reads that one row again, if it is held. True once the answer is taken, false: not read. Without
   * a connection it waits for the next one.
   */
  reread(position: number): Promise<boolean>;
  /** Reads the state around the rows. True once one that was asked for after this is there, false: let go before. */
  restate(): Promise<boolean>;
  /** The answer of `agents.configure`. */
  accept(next: ChatConversation): void;
  /** Where the reader is: it decides which rows are let go, and where to start again. */
  place(at: number | "end"): void;
  /** Subscribes while anyone holds it. */
  retain(): () => void;
}

interface Feeds {
  byId: Map<string, Held>;
  used: Set<Held>;
  /** Let go, the one left longest ago first. */
  left: Set<Held>;
}
const windows = new WeakMap<RpcClient, Feeds>();

export function feedOf(client: RpcClient, id: string): Feed {
  let feeds = windows.get(client);
  if (!feeds) {
    feeds = { byId: new Map(), used: new Set(), left: new Set() };
    windows.set(client, feeds);
  }
  let feed = feeds.byId.get(id);
  if (!feed) {
    feed = new Held(client, id, feeds);
    feeds.byId.set(id, feed);
  }
  return feed;
}

/** A pane can take over the same reader in its layout effect. Never create
 * a feed for an unseen task, or subscribe twice for a reader still in use. */
export function resumeHeld(client: RpcClient, id: string) {
  const feeds = windows.get(client);
  const feed = feeds?.byId.get(id);
  if (feed && feeds?.left.has(feed) && feed.open().length) return feed.retain();
}

/** Lets go of the conversations of these tasks. Their records were deleted. */
export function dropFeeds(client: RpcClient, ids: ReadonlySet<string>): void {
  const feeds = windows.get(client);
  for (const id of ids) feeds?.byId.get(id)?.drop();
}

function evict({ byId, used, left }: Feeds) {
  for (const oldest of left) {
    if (used.size + left.size <= KEPT) return;
    left.delete(oldest);
    if (byId.get(oldest.id) === oldest) byId.delete(oldest.id);
  }
}

const positionsOf = (items: TimelineItem[]) => items.map((item) => item.position);

class Held implements Feed {
  private readonly store: Store;
  private reader?: ReturnType<typeof follow>;
  private holders = 0;
  private dropped = false;
  private readonly listeners = new Map<What, Set<() => void>>();
  /** What was last told. */
  private timeline: Timeline;
  private rows = new Map<number, TimelineItem>();
  private places: readonly number[] = [];
  private around = { older: false, newer: false };
  private answered?: number;
  private end = 0;
  private opened: readonly number[] = [];
  private state: { loading: boolean; error: RpcError | null } = { loading: true, error: null };
  private told?: ChatConversation;
  private sent: ReadonlySet<string>;
  private judged = 0;

  constructor(
    private readonly client: RpcClient,
    readonly id: string,
    private readonly feeds: Feeds,
  ) {
    this.store = blank(id);
    this.timeline = this.store.timeline;
    this.sent = this.store.delivered;
  }

  positions = () => this.places;
  row = (position: number) => this.rows.get(position);
  conversation = () => this.told;
  edges = () => this.around;
  status = () => this.state;
  delivered = () => this.sent;
  lastAnswer = () => this.answered;
  last = () => this.end;
  open = () => this.opened;
  gone = (instruction: string) => gone(this.store, instruction);

  subscribe = (what: What, run: () => void) => {
    let set = this.listeners.get(what);
    if (!set) {
      set = new Set();
      this.listeners.set(what, set);
    }
    set.add(run);
    return () => {
      set.delete(run);
      if (!set.size && this.listeners.get(what) === set) this.listeners.delete(what);
    };
  };
  private readonly files = new Set<(files: ClosedFile[]) => void>();
  onFiles = (run: (files: ClosedFile[]) => void) => {
    this.files.add(run);
    return () => this.files.delete(run);
  };
  loadOlder = () => this.reader?.loadOlder();
  loadNewer = () => this.reader?.loadNewer();
  retry = () => this.reader?.retry();
  toEnd = () => this.reader?.toEnd() ?? Promise.resolve();
  show = (position: number) => {
    // A held row is there at once, unless a read the reader asked for may move the window.
    if (this.rows.has(position) && (this.reader?.idle() ?? true)) {
      this.store.at = position;
      return Promise.resolve(true);
    }
    return this.reader?.show(position) ?? Promise.resolve(false);
  };
  reread = (position: number) => this.reader?.reread(position) ?? Promise.resolve(false);
  restate = () => this.reader?.restate() ?? Promise.resolve(false);
  missed = (instruction: string) => {
    this.store.missed.set(instruction, { asks: this.store.asks });
    this.store.judged++;
    this.publish();
    // The rows are read after it.
    void this.restate();
  };
  accept = (next: ChatConversation) => {
    if (this.reader) return this.reader.accept(next);
    takeState(this.store, next, ++this.store.asks);
    this.publish();
  };
  place = (at: number | "end") => {
    this.store.at = at;
  };
  retain = () => {
    if (++this.holders === 1) {
      const { left, used, byId } = this.feeds;
      left.delete(this);
      used.add(this);
      if (!byId.has(this.id)) byId.set(this.id, this);
      evict(this.feeds);
      this.reader = follow(this.client, this.store, this.publish, (files) => {
        for (const run of this.files) run(files);
      });
    }
    let holding = true;
    return () => {
      if (!holding) return;
      holding = false;
      if (--this.holders) return;
      this.reader?.close();
      this.reader = undefined;
      this.store.timeline = around(this.store.timeline, this.store.at, AWAY);
      this.publish();
      this.feeds.used.delete(this);
      if (this.dropped) return this.drop();
      this.feeds.left.add(this);
      evict(this.feeds);
    };
  };
  /** While it is drawn it stays the same one: another one would read again what is not there. */
  drop = () => {
    this.dropped = true;
    if (this.holders) return;
    this.feeds.left.delete(this);
    if (this.feeds.byId.get(this.id) === this) this.feeds.byId.delete(this.id);
  };

  /** Tells those whose part changed, after every part is in place. */
  private readonly publish = () => {
    const { store } = this;
    const changed: What[] = [];
    let rows = store.last !== this.end;
    this.end = store.last;
    if (store.timeline !== this.timeline) {
      this.timeline = store.timeline;
      const { items, more, newer } = store.timeline;
      const before = this.rows;
      this.rows = new Map(items.map((item) => [item.position, item]));
      for (const what of this.listeners.keys())
        if (typeof what === "number" && before.get(what) !== this.rows.get(what)) changed.push(what);
      // Held rows have no gap, so the ends and the count tell them apart.
      const same =
        items.length === this.places.length &&
        items[0]?.position === this.places[0] &&
        items.at(-1)?.position === this.places.at(-1);
      if (!same) this.places = positionsOf(items);
      const moved = more !== this.around.older || newer !== this.around.newer;
      if (moved) this.around = { older: more, newer };
      const answered = newer ? undefined : items.findLast((item) => item.body.kind === "answer")?.position;
      const open = positionsOf(items.filter((item) => item.open));
      const others = open.join() !== this.opened.join();
      if (others) this.opened = open;
      rows ||= !same || moved || others || answered !== this.answered;
      this.answered = answered;
    }
    if (rows) changed.push("rows");
    if (store.conversation !== this.told) {
      this.told = store.conversation;
      changed.push("conversation");
    }
    const error = store.readError ?? store.stateError;
    const loading = !store.loaded && !error;
    if (loading !== this.state.loading || error !== this.state.error) {
      this.state = { loading, error };
      changed.push("status");
    }
    if (store.judged !== this.judged) {
      this.judged = store.judged;
      this.sent = store.delivered;
      changed.push("delivered");
    }
    for (const what of changed) for (const run of [...(this.listeners.get(what) ?? [])]) run();
  };
}
