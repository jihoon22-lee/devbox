import { type RefObject, useLayoutEffect } from "react";

/**
 * Tells the style sheet, as `--around`, how much of its row stands around `area`: the title, the answers in as many
 * lines as they take, what is said under them. In a low pane `area` gets what the list has left beside that.
 */
export function useAround(area: RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    const el = area.current;
    const row = el?.closest<HTMLElement>("[data-row]");
    if (!el || !row) return;
    const tell = () => el.style.setProperty("--around", `${row.offsetHeight - el.offsetHeight}px`);
    tell();
    const sizes = new ResizeObserver(tell);
    sizes.observe(row);
    return () => sizes.disconnect();
  }, [area]);
}
