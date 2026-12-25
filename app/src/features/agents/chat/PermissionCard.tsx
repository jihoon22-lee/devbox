import { type KeyboardEvent, type ReactNode, useContext, useRef, useState } from "react";
import type { ChatFile } from "../../../rpc/gen/rpc";
import { Answers } from "./Answers";
import c from "./Card.module.css";
import { AskedContext } from "./CardButton";
import s from "./Chat.module.css";
import { cardTitle, drawnLines, lineCount } from "./cardRules";
import { changeText, cutText, folderText } from "./chatText";
import type { Feed } from "./feed";
import { ChatDiff } from "./rows/ChatDiff";
import { More } from "./rows/Output";
import { useAround } from "./useAround";
import { useRow } from "./useFeed";
import { useSeenEnd } from "./useSeenEnd";

/** Lines of all the changes together that are drawn before [모두 보기]. */
const SHOWN = 2000;
const total = (lines: number[]) => lines.reduce((sum, each) => sum + each, 0);

const UNFOLD = "변경 내용을 모두 펼친 뒤 허용할 수 있습니다.";
const SCROLL = "끝까지 내려 본 뒤 허용할 수 있습니다.";

/** What is asked, where it is a box of its own that scrolls. */
const SCROLLS = {
  role: "group",
  "aria-label": "요청 내용",
  tabIndex: 0,
  onKeyDown(event: KeyboardEvent) {
    // To its own ends: the list takes these keys to those of the conversation.
    if (event.key === "Home" || event.key === "End") event.stopPropagation();
  },
};

/** The first `lines` lines of a change. */
function Change({ file, lines, keep }: { file: ChatFile; lines: number; keep: string }) {
  // What there is of it comes after more than can be drawn at once.
  if (!lines && lineCount(file)) return null;
  return <ChatDiff file={file} keep={keep} lines={lines} wrap />;
}

/**
 * An approval. All of it is shown before it can be allowed: nothing is folded, nothing stands beyond the side, and
 * where a low pane makes it scroll its end has to have been in view. What was unfolded belongs to this one content:
 * it is not kept for the next.
 */
export function PermissionCard({ feed, position }: { feed: Feed; position: number }): ReactNode {
  const item = useRow(feed, position);
  const before = useRow(feed, position - 1);
  const [all, setAll] = useState(false);
  const id = useContext(AskedContext);
  const asked = useRef<HTMLDivElement>(null);
  // First: what is seen depends on the height that this gives.
  useAround(asked);
  const end = useSeenEnd(asked);
  if (item?.body.kind !== "request" || item.body.ask.type !== "permission") return null;
  const { body } = item;
  const { subject, folder, reason, files } = item.body.ask;
  const lines = total(files.map(lineCount));
  const drawn = drawnLines(files, all ? lines : SHOWN);
  const more = total(drawn) < lines;
  return (
    <div className={c.approval}>
      <h3 id={`${id}title`}>{cardTitle(body, before?.body)}</h3>
      <div ref={asked} className={c.asked} data-asked {...(end.scrolls && SCROLLS)}>
        <div>
          {subject ? (
            <div id={`${id}what`} className={s.code}>
              {subject}
            </div>
          ) : (
            // The names without the changes, for `aria-describedby`.
            <p id={`${id}what`} hidden>
              {files.map((file) => `${changeText(file.change)} ${file.path}`).join(", ")}
            </p>
          )}
          {files.length > 0 && (
            <ul className={s.files}>
              {files.map((file, index) => (
                <li key={index}>
                  <span>
                    {changeText(file.change)} {file.path}
                  </span>
                  <Change file={file} lines={drawn[index]!} keep={`${position}:${index}`} />
                </li>
              ))}
            </ul>
          )}
          {more && <More lines={lines} cut={cutText("처음", SHOWN, lines - SHOWN)} onClick={() => setAll(true)} />}
          {folder && <p className={s.note}>{folderText(folder)}</p>}
          {reason && <div className={s.text}>{reason}</div>}
        </div>
      </div>
      <Answers item={item} body={body} hold={more ? UNFOLD : end.seen ? undefined : SCROLL} seen={end.look} />
    </div>
  );
}
