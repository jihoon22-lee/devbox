import type { FocusEvent } from "react";

/** `onFocus` of a box that scrolls. The browser leaves a button of which a part is in sight where it is. */
export function showFocused({ currentTarget, target }: FocusEvent) {
  // Not one of a dialog, which is drawn elsewhere.
  if (!currentTarget.contains(target) || !target.matches("button")) return;
  target.scrollIntoView?.({ block: "nearest", inline: "nearest" });
}
