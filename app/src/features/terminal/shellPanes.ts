import { useEffect, useRef } from "react";
import { useRpcSession } from "../../rpc/RpcProvider";
import { prune, targetsIn } from "../../workbench/layout";
import { openTarget, type Show } from "../../workbench/open";
import { changeLayout, useWorkbench } from "../../workbench/store";
import { shellOf } from "../../workbench/target";
import { useNewTerminal } from "./newTerminal";
import { useSessions } from "./useSessions";

/** The shells a start configuration opened that no list is new enough to know yet. */
let launched: { ids: Set<string>; rev: string } | undefined;

/** Keeps the shell panes in step with the shell list. The main window's `Shell` calls it once. */
export function useShellPanes(): void {
  const shells = useWorkbench((state) =>
    state.layout.tabs.some((tab) => targetsIn(tab.root).some((target) => shellOf(target) !== undefined)),
  );
  // Neither the end of a shell nor its change of folder is published: poll while the user looks at one.
  const shown = useWorkbench((state) =>
    state.layout.tabs.some(
      (tab) => tab.id === state.layout.active && targetsIn(tab.root).some((target) => shellOf(target) !== undefined),
    ),
  );
  const list = useSessions({ enabled: shells, poll: shown });
  const creating = useNewTerminal((state) => state.busy);
  const { client, state } = useRpcSession();
  /** The connection of the last run, and when the list it could not vouch for was read. */
  const since = useRef({ welcome: client.welcomeCount, read: 0 });
  useEffect(() => {
    // A lost connection cancels the reads and leaves the old list looking settled. It stays the old one
    // after the reconnect until a read of the new connection replaces it.
    if (since.current.welcome !== client.welcomeCount)
      since.current = { welcome: client.welcomeCount, read: list.dataUpdatedAt };
    // The client too: it changes at once, and a cancelled read can be drawn before the context says so.
    if (state !== "ready" || client.state !== "ready" || list.dataUpdatedAt <= since.current.read) return;
    // Only a whole list that is read and settled can say that a shell is gone.
    if (!list.data || list.isError || list.isFetching || creating) return;
    const alive = new Set(list.items.filter((session) => session.alive).map((session) => session.id));
    if (launched && BigInt(list.data.rev) < BigInt(launched.rev)) for (const id of launched.ids) alive.add(id);
    else launched = undefined;
    // Not `closeTargets`: the focus must not go on into the next shell.
    changeLayout((layout) => prune(layout, (target) => target.kind !== "terminal" || alive.has(target.id)));
  }, [client, state, list.data, list.dataUpdatedAt, list.items, list.isError, list.isFetching, creating]);
}

/** Opens a tab for each shell of a start configuration and picks the last. `rev` fences an older list. */
export function openLaunched(ids: string[], rev: string, show: Show): void {
  if (!ids.length) return;
  launched = {
    ids: new Set([...(launched?.ids ?? []), ...ids]),
    rev: launched && BigInt(launched.rev) > BigInt(rev) ? launched.rev : rev,
  };
  for (const [index, id] of ids.entries())
    openTarget({ kind: "terminal", id }, { show: index === ids.length - 1 ? show : "behind" });
}
