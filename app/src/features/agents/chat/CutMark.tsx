import type { ReactNode } from "react";
import s from "./CutMark.module.css";

/**
 * Stands where a text is cut and tells a copy of it so. It is not on the screen, where [모두 보기] says the
 * same: the text of a button is not copied.
 */
export function CutMark({ children }: { children: string }): ReactNode {
  return (
    <div className={s.mark} hidden>
      {children}
    </div>
  );
}
