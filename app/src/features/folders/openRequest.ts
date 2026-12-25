import { useLayoutEffect, useState } from "react";

/** A file that a screen is asked to show. */
export interface OpenRequest {
  path: string;
  line?: number;
  replaceId?: string;
  /** Only grows in this window. */
  version: number;
}

let last = 0;
export const openRequest = (path: string, line?: number): OpenRequest => ({ path, line, version: ++last });

/** The last request each screen has handled. Outside the screen: it comes back with the same request. */
const handled = new Map<string, number>();

/**
 * Hands each request to `apply` once, before the screen is painted. True until then: what was chosen
 * before must not be drawn, or it would read its file and take back its place.
 */
export function useOpenRequest(
  screen: string,
  open: OpenRequest | undefined,
  apply: (open: OpenRequest) => void,
): boolean {
  const [done, setDone] = useState(() => handled.get(screen) ?? 0);
  const pending = !!open && open.version > done;
  useLayoutEffect(() => {
    if (!pending) return;
    handled.set(screen, open.version);
    apply(open);
    setDone(open.version);
  });
  return pending;
}
