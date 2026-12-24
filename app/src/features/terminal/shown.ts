import { useId, useLayoutEffect, useRef, useSyncExternalStore } from "react";
import { useLayout } from "../../shell/layout";
import { paneIds } from "../../workbench/layout";
import { usePane } from "../../workbench/pane";
import { useWorkbench } from "../../workbench/store";

/*
 * A shell has one size, so one place of this window attaches it: the one opened last, or where the
 * user pressed [여기서 보기]. A place keeps its rank while it is not on screen (a hidden tab, a list
 * read again), so that coming back never takes the shell from the place that has it by then.
 */

export type ShellPlace = "terminal" | "agent" | "bottom";
/** A pane by its ID, or the bottom panel. */
type Owner = number | string;
interface Entry {
  owner: Owner;
  place: ShellPlace;
  onScreen: boolean;
}

/** The places of each shell, the holder last among those on screen. */
const shells = new Map<string, Entry[]>();
const listeners = new Set<() => void>();
const subscribe = (changed: () => void) => {
  listeners.add(changed);
  return () => listeners.delete(changed);
};

function write(id: string, next: Entry[]): void {
  shells.set(id, next);
  for (const changed of listeners) changed();
}
const entries = (id: string) => shells.get(id) ?? [];
const holder = (id: string) => entries(id).findLast((entry) => entry.onScreen);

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
  if (before.bottomOpen && !now.bottomOpen) forget((owner) => owner === "bottom");
});

/** For tests: the places live as long as the window. */
export const forgetShellPlaces = () => shells.clear();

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
    else write(id, last.current ? [entry, ...known] : [...known, entry]);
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
      const mine = id ? entries(id).find((entry) => entry.owner === owner) : undefined;
      if (id && mine) write(id, [...entries(id).filter((entry) => entry !== mine), mine]);
    },
  };
}
