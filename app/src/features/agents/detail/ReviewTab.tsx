import type { ComponentProps, ReactNode } from "react";
import { Button } from "../../../ui";
import { TaskFilesProvider } from "../chat/taskFiles";
import { isChat } from "../model";
import s from "./Detail.module.css";
import { TurnChanges } from "./TurnChanges";

/** An empty choice asks for the latest turn. Without a choice the folder is shown. */
export type Review = { turn?: string };

export function ReviewTab({
  task,
  choice,
  choose,
  show,
  children,
}: ComponentProps<typeof TaskFilesProvider> & {
  choice?: Review;
  choose(next?: Review): void;
}): ReactNode {
  if (!isChat(task)) return children;
  const all = () => choose(undefined);
  return (
    <div className={s.review}>
      <div className={s.reviewActions}>
        <Button size="sm" variant={choice ? "primary" : "secondary"} aria-pressed={!!choice} onClick={() => choose({})}>
          이번 회차
        </Button>
        <Button size="sm" variant={choice ? "secondary" : "primary"} aria-pressed={!choice} onClick={all}>
          전체 변경
        </Button>
      </div>
      {choice ? (
        <TaskFilesProvider task={task} show={show}>
          <TurnChanges key={task.id} id={task.id} turn={choice.turn} visit={(turn) => choose({ turn })} all={all} />
        </TaskFilesProvider>
      ) : (
        <div className={s.content}>{children}</div>
      )}
    </div>
  );
}
