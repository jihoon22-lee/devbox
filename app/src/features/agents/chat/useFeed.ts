import { useCallback, useLayoutEffect, useSyncExternalStore } from "react";
import type { ChatConversation, TimelineItem } from "../../../rpc/gen/rpc";
import { useRpc } from "../../../rpc/RpcProvider";
import { usePageVisible } from "../../../shell/visibility";
import { awaitsApproval } from "./awaits";
import { textKey } from "./content";
import { type Feed, feedOf } from "./feed";

/** The feed of a conversation, held while this is drawn and the window can be seen. */
export function useFeed(id: string): Feed {
  const client = useRpc();
  const visible = usePageVisible();
  const feed = feedOf(client, id);
  // Before the effects of what is drawn with it, which read from it at once.
  useLayoutEffect(() => (visible ? feed.retain() : undefined), [feed, visible]);
  return feed;
}

function usePart<T>(feed: Feed, what: Parameters<Feed["subscribe"]>[0], get: () => T): T {
  const subscribe = useCallback((run: () => void) => feed.subscribe(what, run), [feed, what]);
  return useSyncExternalStore(subscribe, get);
}

export function usePictureTurn(feed: Feed, turn: string | null) {
  return usePart(
    feed,
    "rows",
    () =>
      !!turn &&
      feed.positions().some((position) => {
        const item = feed.row(position);
        return item?.turn === turn && item.body.kind === "user" && !!item.body.images?.length;
      }),
  );
}

export const usePositions = (feed: Feed): readonly number[] => usePart(feed, "rows", () => feed.positions());

export const useRow = (feed: Feed, position: number): TimelineItem | undefined =>
  usePart(feed, position, () => feed.row(position));

export function useConversation(feed: Feed): ChatConversation | undefined;
/** `pick` gives a value or a part of the conversation as it is: its answers are compared by identity. */
export function useConversation<T>(feed: Feed, pick: (now: ChatConversation) => T): T | undefined;
export function useConversation<T>(feed: Feed, pick?: (now: ChatConversation) => T) {
  return usePart(feed, "conversation", () => {
    const now = feed.conversation();
    return now && pick ? pick(now) : now;
  });
}

export const useEdges = (feed: Feed) => usePart(feed, "rows", () => feed.edges());

export const useFeedStatus = (feed: Feed) => usePart(feed, "status", () => feed.status());

/** Whether the row at `position` is the last answer. */
export const useIsLastAnswer = (feed: Feed, position: number) =>
  usePart(feed, "rows", () => feed.lastAnswer() === position);

/** Whether the command or the change at `position` waits for the user's approval. */
export const useAwaits = (feed: Feed, position: number) => usePart(feed, "rows", () => awaitsApproval(feed, position));

export const useLast = (feed: Feed) => usePart(feed, "rows", () => feed.last());

export const useOpenRows = (feed: Feed) => usePart(feed, "rows", () => feed.open());

export const useDelivered = (feed: Feed) => usePart(feed, "delivered", () => feed.delivered());

/** What `gone` says of each of `instructions`. */
export function useFates(feed: Feed, instructions: string[]) {
  const fates = usePart(feed, "delivered", () => instructions.map(feed.gone).join());
  return fates.split(",") as ReturnType<Feed["gone"]>[];
}

/** The text `instruction` went out with, while its row is held. */
export function sentTextOf(feed: Feed, instruction: string): string | undefined {
  const bodyAt = (position: number) => feed.row(position)?.body;
  const at = feed.positions().findLast((position) => {
    const body = bodyAt(position);
    return body?.kind === "user" && body.instruction === instruction;
  });
  const body = at === undefined ? undefined : bodyAt(at);
  return body?.kind === "user"
    ? textKey(
        body.text,
        body.images?.map((i) => i.id),
      )
    : undefined;
}
export const useSentText = (feed: Feed, instruction: string) =>
  usePart(feed, "rows", () => sentTextOf(feed, instruction));

/** A preparation command is running. */
export function usePreparing(feed: Feed): boolean {
  const at = usePart(feed, "rows", () =>
    feed.positions().findLast((position) => feed.row(position)?.body.kind === "preparation"),
  );
  // Positions start at 1.
  return useRow(feed, at ?? 0)?.open ?? false;
}
