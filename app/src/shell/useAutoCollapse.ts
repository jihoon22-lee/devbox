import { type RefObject, useEffect } from "react";
import { autoCollapse, observeFrameHeight, observeFrameWidth, useLayout } from "./layout";

export function useAutoCollapse(frame: RefObject<HTMLElement | null>) {
  useEffect(() => {
    let previous: ReturnType<typeof autoCollapse> | undefined;
    const update = (width: number, height: number) => {
      observeFrameHeight(height);
      observeFrameWidth(width);
      const next = autoCollapse(width, height);
      // Only crossings change the list, so one opened while narrow stays open until the frame narrows again.
      if (next.list && !previous?.list) useLayout.setState({ listAutoCollapsed: true });
      if (!next.list && previous?.list) useLayout.setState({ listAutoCollapsed: false });
      // A wide frame has room for the list: nothing folds it again.
      if (!next.list && useLayout.getState().listShown) useLayout.setState({ listShown: false });
      if (next.bottom && !previous?.bottom && useLayout.getState().bottomOpen)
        useLayout.setState({ bottomOpen: false, bottomAutoCollapsed: true });
      // The shell can restore before the router has mounted the zoomed frame.
      if (!next.bottom && !previous && useLayout.getState().bottomAutoCollapsed)
        useLayout.setState({ bottomOpen: true, bottomAutoCollapsed: false, restoreBottom: true });
      previous = next;
    };
    const viewport = () => update(window.innerWidth, window.innerHeight);
    update(frame.current?.clientWidth || window.innerWidth, frame.current?.clientHeight || window.innerHeight);
    // Observe the whole frame, never the content shortened by the bottom panel.
    const observer =
      typeof ResizeObserver === "undefined"
        ? undefined
        : new ResizeObserver((entries) => {
            const rect = entries[0]?.contentRect;
            if (rect && rect.width > 0 && rect.height > 0) update(rect.width, rect.height);
          });
    if (frame.current) observer?.observe(frame.current);
    if (!observer) window.addEventListener("resize", viewport);
    return () => {
      observeFrameHeight();
      observeFrameWidth();
      observer?.disconnect();
      window.removeEventListener("resize", viewport);
    };
  }, [frame]);
}
