import { type ReactNode, useEffect } from "react";
import type { TimelineItem } from "../../../rpc/gen/rpc";
import { Button } from "../../../ui";
import s from "./Chat.module.css";
import type { Feed } from "./feed";
import { useLast, useRow } from "./useFeed";

/** What was last in the conversation when the reader left its end. */
export interface Left {
  last: number;
  /** How long its text was, where that is known. */
  length?: number;
  /** Something new was there already. It stays so when the row that grew is not held any more. */
  fresh?: boolean;
}

export function textLength(item: TimelineItem | undefined): number {
  const body = item?.body;
  if (!body) return 0;
  if ("output" in body) return body.output.text.length + body.output.leftOut;
  return "text" in body ? body.text.length : 0;
}

/** The way back to the end. Apart from the list, which a piece of text does not draw again. */
export function EndButton({ feed, left, onPress }: { feed: Feed; left: Left; onPress(): void }): ReactNode {
  const last = useLast(feed);
  const length = textLength(useRow(feed, left.last));
  const fresh = !!left.fresh || last > left.last || (left.length !== undefined && length > left.length);
  useEffect(() => {
    left.fresh = fresh;
  }, [left, fresh]);
  return (
    <Button size="sm" className={s.end} onClick={onPress}>
      {fresh ? "새 답변 보기" : "맨 아래로"}
    </Button>
  );
}
