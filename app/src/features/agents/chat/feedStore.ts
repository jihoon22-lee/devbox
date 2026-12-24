import { replaceEqualDeep } from "@tanstack/react-query";
import type { RpcError } from "../../../rpc/client";
import type { ChatConversation } from "../../../rpc/gen/rpc";
import { empty, type Timeline } from "./timeline";

/** A row that is to be read again, and what waits for its answer. */
export interface Waiting {
  done: Promise<boolean>;
  resolve(read: boolean): void;
  /** A read for it was sent. */
  out: boolean;
}

/** What is held of one conversation. It outlives the subscription that fills it. */
export interface Store {
  readonly id: string;
  timeline: Timeline;
  /** The highest position read, also of a row that is not held. */
  last: number;
  loaded: boolean;
  /** Where the reader is. */
  at: number | "end";
  /** Why the rows, and the state around them, could not be read. */
  readError: RpcError | null;
  /** The error of the last read of one row for a card: its next good read takes it back. */
  unread?: RpcError;
  stateError: RpcError | null;
  conversation?: ChatConversation;
  /** Instructions seen as a row, also rows let go since. Replaced, never changed. */
  delivered: ReadonlySet<string>;
  /** Instructions seen in the queue, and by one that left it the reads of changes started by then. */
  queued: Set<string>;
  dropped: Map<string, number>;
  /** Reads of changes started, and the number of the last one that succeeded. */
  started: number;
  finished: number;
  /** Reads of the state asked for. One asked for up to `since` says nothing about the queue. */
  asks: number;
  since: number;
  /** Grows when what `gone` answers may have changed. */
  judged: number;
  rereads: Map<number, Waiting>;
}

export const blank = (id: string): Store => ({
  id,
  timeline: empty,
  last: 0,
  loaded: false,
  at: "end",
  readError: null,
  stateError: null,
  delivered: new Set(),
  queued: new Set(),
  dropped: new Map(),
  started: 0,
  finished: 0,
  asks: 0,
  since: 0,
  judged: 0,
  rereads: new Map(),
});

/** Rows were passed over or read anew: what was seen in the queue says nothing any more. */
export function forget(store: Store) {
  store.queued.clear();
  store.dropped.clear();
  store.since = store.asks;
  store.judged++;
}

export function deliver(store: Store, instructions: string[]) {
  const added = instructions.filter((id) => !store.delivered.has(id));
  if (!added.length) return;
  store.delivered = new Set([...store.delivered, ...added]);
  store.judged++;
}

/**
 * Takes an answer about the state. `asked`: the number of its request. `anyHead`: the first one
 * after the subscription, which is taken also from a database that went back.
 * True: an instruction left the queue without a row, so the changes are to be read.
 */
export function takeState(store: Store, next: ChatConversation, asked: number, anyHead = false): boolean {
  const held = store.conversation;
  if (next.id !== store.id || (held && !anyHead && next.head < held.head)) return false;
  store.conversation = replaceEqualDeep(held, next);
  // `queue` is absent only in a partial answer.
  const items = next.queue?.items;
  if (!items || asked <= store.since) return false;
  const listed = new Set(items.map((item) => item.id));
  let read = false;
  for (const instruction of store.queued) {
    if (listed.has(instruction) || store.dropped.has(instruction)) continue;
    store.dropped.set(instruction, store.started);
    store.judged++;
    read ||= !store.delivered.has(instruction);
  }
  for (const instruction of listed) {
    if (!store.queued.has(instruction) || store.dropped.delete(instruction)) store.judged++;
    store.queued.add(instruction);
  }
  return read;
}

export function gone(store: Store, instruction: string): "sent" | "notSent" | "reading" | "unsure" {
  if (store.delivered.has(instruction)) return "sent";
  if (!store.queued.has(instruction)) return "unsure";
  const from = store.dropped.get(instruction);
  // The daemon writes `Accepted` and the row together: a later read without it means not sent.
  return from === undefined || store.finished <= from ? "reading" : "notSent";
}
