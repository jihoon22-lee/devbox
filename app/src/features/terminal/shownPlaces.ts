/* The places that show each shell. It imports nothing, so that opening a target can reach it. */

export type ShellPlace = "terminal" | "agent" | "bottom";
/** A pane by its ID, or the bottom panel. */
export type Owner = number | string;
export interface Entry {
  owner: Owner;
  place: ShellPlace;
  onScreen: boolean;
}

/** The places of each shell, the holder last among those on screen. */
export const shells = new Map<string, Entry[]>();
const listeners = new Set<() => void>();
export const subscribe = (changed: () => void) => {
  listeners.add(changed);
  return () => listeners.delete(changed);
};

export function write(id: string, next: Entry[]): void {
  shells.set(id, next);
  for (const changed of listeners) changed();
}
export const entries = (id: string) => shells.get(id) ?? [];
export const holder = (id: string) => entries(id).findLast((entry) => entry.onScreen);

let takes = 0;
/** How often the user asked for a shell somewhere: a late answer compares it with its press. */
export const shellTakes = () => takes;

export function move(id: string, owner: Owner, to: "front" | "back"): void {
  if (to === "front") takes += 1;
  const mine = entries(id).find((entry) => entry.owner === owner);
  if (!mine) return;
  const rest = entries(id).filter((entry) => entry !== mine);
  write(id, to === "front" ? [...rest, mine] : [mine, ...rest]);
}

/** The user opened the shell in this pane. A pane not drawn yet joins at the front by itself. */
export const takeShell = (id: string, pane: number) => move(id, pane, "front");

/** The user opened the task in this pane. It may be on another detail tab, so its shell is not named. */
export function takePane(pane: number): void {
  for (const id of shells.keys()) move(id, pane, "front");
}

/** The bottom panel gives up its rank everywhere: what it shows next was not opened by the user. */
export function demoteBottom(): void {
  for (const id of shells.keys()) move(id, "bottom", "back");
}
