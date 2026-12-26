import type { ReactNode } from "react";
import s from "./notes.module.css";

/** How a section of the side panel is shown: in a narrow pane only its head line, until it is pressed. */
export interface SectionFold {
  narrow: boolean;
  open: boolean;
  onToggle(): void;
}

export function PanelSection({
  as: Element,
  name,
  count,
  narrow,
  open,
  onToggle,
  children,
}: SectionFold & { as: "nav" | "aside"; name: string; count: number | undefined; children: ReactNode }) {
  const title = count === undefined ? name : `${name} ${count}`;
  const shown = !narrow || open;
  return (
    <Element className={s.section} aria-label={name} data-open={shown || undefined}>
      <h3 className={s.panelTitle}>
        {narrow ? (
          <button type="button" className={s.sectionHead} aria-expanded={open} onClick={onToggle}>
            {title}
          </button>
        ) : (
          title
        )}
      </h3>
      {shown && children}
    </Element>
  );
}
