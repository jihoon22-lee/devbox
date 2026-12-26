import { type FocusEvent, type ReactNode, type RefObject, useId, useRef } from "react";
import { Button } from "../../../ui";
import { useKept } from "../../../workbench/kept";
import s from "./Detail.module.css";

/** Whether this pane shows what is known of a conversation's task, which a low pane folds away. */
export function useTaskFold() {
  const [open, setOpen] = useKept("detail.top", false);
  return { id: useId(), open, setOpen, box: useRef<HTMLElement>(null), button: useRef<HTMLButtonElement>(null) };
}
type Fold = ReturnType<typeof useTaskFold>;

/** Another height of the pane may hide what has the focus, which the browser then drops: `next` gets it. */
function passOn(event: FocusEvent, next: RefObject<HTMLElement | null>) {
  const { target, currentTarget, relatedTarget } = event;
  // Not where it went elsewhere, nor in a menu, which is drawn elsewhere, nor where its button is gone for good.
  if (relatedTarget || !currentTarget.contains(target) || !target.isConnected) return;
  if (target.checkVisibility?.() !== false) return;
  const { current } = next;
  (current?.matches("button") ? current : current?.querySelector<HTMLElement>("button:enabled"))?.focus();
}

/** What is known of the task. `Detail.module.css` says when it is folded away. */
export function TaskFold({ fold, children }: { fold: Fold; children: ReactNode }): ReactNode {
  return (
    <section
      aria-label="작업 정보와 알림"
      ref={fold.box}
      id={fold.id}
      className={s.about}
      data-open={fold.open || undefined}
      onBlur={(event) => passOn(event, fold.button)}
    >
      {children}
    </section>
  );
}

/** Shown only in a low pane. */
export function UnfoldButton({ fold }: { fold: Fold }): ReactNode {
  return (
    <Button
      ref={fold.button}
      size="sm"
      className={s.unfold}
      aria-expanded={fold.open}
      aria-controls={fold.id}
      onClick={() => fold.setOpen(!fold.open)}
      onBlur={(event) => passOn(event, fold.box)}
    >
      작업 정보
    </Button>
  );
}
