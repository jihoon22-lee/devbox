import { inRegion } from "../../../workbench/regions";

let offered: (() => void) | undefined;

/** The [중단] of the active pane, while it can be pressed there. Returns what takes it back. */
export function offerStop(run: () => void): () => void {
  offered = run;
  return () => {
    if (offered === run) offered = undefined;
  };
}

/** Whether the key is ours. Otherwise it goes on to what has the focus, as it does in the panel at the bottom. */
export const canStop = (): boolean => !!offered && !inRegion("bottom");

/** False: there is no answer to stop. */
export function stopHere(): boolean {
  offered?.();
  return !!offered;
}
