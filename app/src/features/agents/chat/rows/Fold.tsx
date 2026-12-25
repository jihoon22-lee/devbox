import { ChevronDown, ChevronRight } from "lucide-react";
import type { ReactNode } from "react";
import type { ItemStatus } from "../../../../rpc/gen/rpc";
import s from "../Chat.module.css";
import { useOpened } from "../opened";
import { useTaskFiles } from "../taskFiles";

/** One line and what is under it, which is not made while it is folded. */
export function Fold({
  keep,
  head,
  first = false,
  beside,
  children,
}: {
  /** "<position>:<part>": it stays as it is while its row is off screen, or another tab is looked at. */
  keep: string;
  /** Stands inside the button. */
  head: ReactNode;
  /** Open until the reader presses it. */
  first?: boolean;
  /** What else can be done with the row. A button cannot stand in a button. */
  beside?: ReactNode;
  children(): ReactNode;
}): ReactNode {
  const [open, setOpen] = useOpened(keep, first);
  const Chevron = open ? ChevronDown : ChevronRight;
  return (
    <>
      <div className={s.line}>
        <button type="button" className={s.head} data-selectable aria-expanded={open} onClick={() => setOpen(!open)}>
          <Chevron size={14} aria-hidden="true" />
          {head}
        </button>
        {beside}
      </div>
      {open && <div className={s.under}>{children()}</div>}
    </>
  );
}

const STATUS: Record<Exclude<ItemStatus, "done">, string> = {
  running: "실행 중",
  failed: "실패",
  refused: "거절됨",
  stopped: "중단됨",
};

/** How it went. What went well takes the least room, and is still said to a screen reader. */
export function Status({
  status,
  exitCode,
  awaits,
}: {
  status: ItemStatus;
  exitCode?: number;
  /** Nothing of it runs before the user has allowed it. */
  awaits?: boolean;
}): ReactNode {
  return (
    <>
      <span className={s.state}>
        {status === "done" ? (
          <>
            <span aria-hidden="true">✓</span>
            <span className={s.spoken}>완료</span>
          </>
        ) : awaits ? (
          "허락을 기다리는 중"
        ) : (
          STATUS[status]
        )}
      </span>
      {exitCode !== undefined && <span className={s.state}> 종료 코드 {exitCode}</span>}
    </>
  );
}

/** A path in a folded line, as seen from the work folder. Its folders give way before its name does. */
export function ShortPath({ path }: { path: string }): ReactNode {
  const short = useTaskFiles().inside(path) ?? path;
  const name = short.lastIndexOf("/") + 1;
  return (
    <span className={s.path} title={path}>
      <span>{short.slice(0, name)}</span>
      <span>{short.slice(name)}</span>
    </span>
  );
}
