import { type ReactNode, useEffect, useRef, useState } from "react";
import type { TimelineItem } from "../../../rpc/gen/rpc";
import { usePageVisible } from "../../../shell/visibility";
import s from "./Chat.module.css";
import { noticeText } from "./chatText";
import type { Feed } from "./feed";
import { plainText } from "./markdown/plain";

/** The state of a conversation may come before its rows. */
const SETTLE_MS = 500;
/** The characters read of an answer. */
const MOST = 300;

/**
 * What is told of the turn `id`, which is over. `undefined`: its rows do not say it yet, or never will. An answer that
 * was finished on the way is taken for the last one while that is not here: nothing tells them apart.
 */
function endOf(feed: Feed, id: string): string | undefined {
  let failed: string | undefined;
  let answer: TimelineItem | undefined;
  for (const position of feed.positions()) {
    const row = feed.row(position);
    if (row?.turn !== id) continue;
    // Not the last one of the conversation: the next turn may be writing already.
    if (row.body.kind === "answer") answer = row;
    if (row.body.kind !== "notice") continue;
    if (row.body.code === "turnStopped") return noticeText(row.body);
    if (row.body.code === "turnFailed") failed = noticeText(row.body);
  }
  if (failed !== undefined) return failed;
  // An answer that is held need not be the last one of the turn.
  if (feed.edges().newer) return "답변이 끝났습니다";
  if (answer?.body.kind !== "answer" || answer.open) return undefined;
  return plainText(answer.body.text, MOST) + (answer.body.questions.length ? " 질문이 있습니다." : "");
}

/** Tells a screen reader once how an answer ended: never its pieces, nor what was over before it was looked at. */
export function Announcer({ feed, title }: { feed: Feed; title: string }): ReactNode {
  const visible = usePageVisible();
  const [words, setWords] = useState("");
  const name = useRef(title);
  name.current = title;

  useEffect(() => {
    setWords("");
    if (!visible) return;
    const release = feed.retain();
    let running: string | undefined;
    let over: string | undefined;
    let due = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    /** `late`: its end was held before and said nothing. Rows that are let go since then say no more of it. */
    const tell = (late = true) => {
      if (over === undefined || !due) return;
      const away = late && feed.edges().newer;
      const end = away ? undefined : endOf(feed, over);
      if (end === undefined && !running && !away) return;
      over = undefined;
      if (end !== undefined) setWords(`${name.current}: ${end}`);
    };
    const look = () => {
      const now = feed.conversation()?.turn?.id;
      if (now === running) return;
      // The same words are read again only by a box that was empty.
      setWords("");
      if (running !== undefined) {
        over = running;
        due = false;
        clearTimeout(timer);
        timer = setTimeout(() => {
          due = true;
          tell(false);
        }, SETTLE_MS);
      }
      running = now;
      tell();
    };
    let leave = [release];
    // The held state may be of before the window was hidden: what ended since is not told.
    void feed.restate().then((read) => {
      if (!read || !leave.length) return;
      running = feed.conversation()?.turn?.id;
      leave.push(
        feed.subscribe("conversation", look),
        feed.subscribe("rows", () => tell()),
      );
    });
    return () => {
      clearTimeout(timer);
      for (const each of leave) each();
      leave = [];
    };
  }, [feed, visible]);

  return (
    <div aria-live="polite" className={s.spoken}>
      {words}
    </div>
  );
}
