import { useId, useLayoutEffect, useRef, useSyncExternalStore } from "react";
import { useLayout } from "../../shell/layout";
import { paneIds } from "../../workbench/layout";
import { usePane } from "../../workbench/pane";
import { useWorkbench } from "../../workbench/store";
import { useCurrentProject } from "../projects/store";
import {
  demoteBottom,
  entries,
  holder,
  move,
  type Owner,
  type ShellPlace,
  shells,
  subscribe,
  write,
} from "./shownPlaces";

export type { ShellPlace };

/*
 * A shell has one size, so one place of this window attaches it: the one the user opened last, or
 * where they pressed [여기서 보기]. A place keeps its rank while it is not on screen (a hidden tab),
 * so that coming back by itself never takes the shell from the place that has it by then.
 */

/** Set by a change of scope until the panel is closed: a shell the panel first shows then joins at the back. */
let rescoped = false;
useCurrentProject.subscribe((now, before) => {
  // Everything and unlinked share one shell: only another project changes what the panel shows.
  if (now.id === before.id) return;
  rescoped = true;
  demoteBottom();
});

/** A closed pane or panel is opened anew: it has no rank left. */
function forget(gone: (owner: Owner) => boolean): void {
  for (const [id, places] of shells) {
    const kept = places.filter((entry) => !gone(entry.owner));
    if (kept.length !== places.length) write(id, kept);
  }
}
useWorkbench.subscribe((now, before) => {
  if (now.layout === before.layout || !shells.size) return;
  const open = new Set(now.layout.tabs.flatMap((tab) => paneIds(tab.root)));
  forget((owner) => typeof owner === "number" && !open.has(owner));
});
useLayout.subscribe((now, before) => {
  if (!before.bottomOpen || now.bottomOpen) return;
  rescoped = false;
  forget((owner) => owner === "bottom");
});

/** For tests: the places live as long as the window. */
export function forgetShellPlaces(): void {
  shells.clear();
  rescoped = false;
}

/**
 * Notes that this screen shows the shell `id`; only the one that is `here` may attach it. Without an
 * ID nothing is noted. `behind` joins at the back of the line, and counts only for a new place.
 */
export function useShellPlace(
  id: string | undefined,
  place: ShellPlace,
  behind = false,
): { here: boolean; elsewhere?: ShellPlace; take(): void } {
  const pane = usePane();
  const own = useId();
  const owner: Owner = place === "bottom" ? "bottom" : (pane.id ?? own);
  const last = useRef(behind);
  last.current = behind;
  // Before the first paint, so that two places never attach together.
  useLayoutEffect(() => {
    if (!id) return;
    const known = entries(id);
    const entry = { owner, place, onScreen: true };
    if (known.some((other) => other.owner === owner))
      write(
        id,
        known.map((other) => (other.owner === owner ? entry : other)),
      );
    else write(id, last.current || (owner === "bottom" && rescoped) ? [entry, ...known] : [...known, entry]);
    return () =>
      write(
        id,
        entries(id).map((other) => (other.owner === owner ? { ...other, onScreen: false } : other)),
      );
  }, [id, owner, place]);
  const top = useSyncExternalStore(subscribe, () => (id ? holder(id) : undefined));
  return {
    here: top?.owner === owner,
    elsewhere: top && top.owner !== owner ? top.place : undefined,
    take: () => {
      if (id) move(id, owner, "front");
    },
  };
}
