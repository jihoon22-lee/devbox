import type { DocKey } from "../../rpc/gen/rpc";
import { askedFor } from "../../workbench/documents";
import { findPane } from "../../workbench/layout";
import { openTarget, type Show } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import { documentTarget, targetKey } from "../../workbench/target";
import { keyId } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { type CodeLocation, toDocKey, validCodeKey } from "./editor/location";
import { useSource } from "./store";

let sequence = 0;

/**
 * What an open adds to the layout change: the line to move to, and for a restored pane that the user asks
 * for again another look at the disk. Read before the open, applied by the result once it was not refused.
 */
export function prepareOpen(file: DocKey, location?: CodeLocation): () => void {
  const id = keyId(file);
  const again =
    !!findPane(useWorkbench.getState().layout, targetKey(documentTarget(file))) &&
    !useDocuments.getState().find(file) &&
    (askedFor(file) === 0 || id in useSource.getState().checks);
  return () => {
    const { locations, checks } = useSource.getState();
    if (again) useSource.setState({ checks: { ...checks, [id]: (checks[id] ?? 0) + 1 } });
    if (location) useSource.setState({ locations: { ...locations, [id]: { ...location, request: ++sequence } } });
  };
}

/** The only way to open a project file. `false` without room, in a closing window or for a wrong path. */
export function openFile(
  key: DocKey,
  options: { place?: "tab" | "preview" | "right" | "down"; show?: Show; location?: CodeLocation } = {},
): boolean {
  if (!validCodeKey(key)) return false;
  // Search results carry more than a key: only the root and the path go on.
  const file = toDocKey(key);
  const apply = prepareOpen(file, options.location);
  if (!openTarget(documentTarget(file), { place: options.place, show: options.show })) return false;
  apply();
  return true;
}
