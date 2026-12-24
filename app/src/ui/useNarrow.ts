import { type RefObject, useLayoutEffect, useState } from "react";

/**
 * Whether `element` is narrower than `width`, in its own CSS pixels: the UI scale is already in them.
 * An element without a size (hidden, or without layout) is not narrow.
 */
export function useNarrow(element: RefObject<HTMLElement | null>, width: number): boolean {
  const [narrow, setNarrow] = useState(false);
  useLayoutEffect(() => {
    const node = element.current;
    if (!node) return;
    const measure = () => setNarrow(node.clientWidth > 0 && node.clientWidth < width);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  }, [element, width]);
  return narrow;
}
