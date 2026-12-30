import type { EditorView } from "@codemirror/view";
import { useEffect, useLayoutEffect, useRef } from "react";
import { create } from "zustand";
import type { NoteFound } from "../../rpc/gen/rpc";
import { askedFor } from "../../workbench/documents";
import { findPane } from "../../workbench/layout";
import { openTarget } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import { targetKey } from "../../workbench/target";
import { whenQuiet } from "../documents/compositionState";
import { useDocuments } from "../documents/store";
import { noteKey, noteTarget, VAULT } from "./notePaths";

/** "This place of this note": a heading by name, or a position in the note's text. */
export type Place = { heading: string } | { at: number } | { found: NoteFound };

export type PendingPlace =
  | Exclude<Place, { found: NoteFound }>
  | { found: NoteFound; opening: number; origin: Element | null };

/** What still waits for its note to show, by path. */
export const usePlaces = create<{ places: Readonly<Record<string, PendingPlace>> }>()(() => ({ places: {} }));

function put(path: string, place: PendingPlace | undefined): void {
  usePlaces.setState(({ places }) => {
    const next = { ...places };
    if (place) next[path] = place;
    else delete next[path];
    return { places: next };
  });
}

/** Asks the screen of the note `path`, shown now or later, to go there. */
export function requestPlace(path: string, place: Place, origin = document.activeElement): void {
  put(path, "found" in place ? { ...place, opening: askedFor(noteKey(path)), origin } : place);
}
/** A later opening of the note without a place must not go to an old one. */
export function forgetPlace(path: string): void {
  if (usePlaces.getState().places[path]) put(path, undefined);
}

export function openNoteResult({ path, found }: { path: string; found?: NoteFound }, how?: "visible" | "tab"): void {
  forgetPlace(path);
  // A single press keeps the list focused while the preview opens, possibly after another tab closes.
  const origin = how === "visible" ? document.activeElement : null;
  openTarget(noteTarget(path), {
    place: how === "tab" ? "tab" : "preview",
    show: how === "visible" ? "visible" : undefined,
    ...(found && { onOpened: () => requestPlace(path, { found }, origin) }),
  });
}

/** A missing file or failed claim can be retried in the same pane. */
export function useForgetFailedPlace(path: string, missing: boolean): void {
  const failed = useDocuments((state) => {
    const doc = state.find(noteKey(path));
    // Before the first connection the store reports connection_lost and automatically claims again.
    return (
      (!!doc && state.closingDocs[doc.id] === "claimFailed") ||
      (doc?.state === "Loading" && !!doc.error && doc.error !== "connection_lost") ||
      (!!doc?.readOnly && doc.readOnly.reason !== "leased_elsewhere")
    );
  });
  useForgetFound(path, missing || failed);
}

export function useForgetFound(path: string, failed: boolean): void {
  const place = usePlaces((state) => (failed ? state.places[path] : undefined));
  useLayoutEffect(() => {
    if (place && "found" in place) forgetPlace(path);
  }, [path, place]);
}

// An explicit retry replaces the document. Automatic startup claims keep its identity.
useDocuments.subscribe(({ docs }, before) => {
  if (docs === before.docs) return;
  const { places } = usePlaces.getState();
  for (const path in places) {
    const place = places[path];
    if (!place || !("found" in place)) continue;
    const old = Object.values(before.docs).find((doc) => doc.key.root === VAULT && doc.key.path === path);
    if (old && docs[old.id]?.key.path !== path) forgetPlace(path);
  }
});

// A pane closed or replaced before its note showed takes the waiting place with it.
useWorkbench.subscribe(({ layout }, before) => {
  if (layout === before.layout) return;
  for (const path of Object.keys(usePlaces.getState().places)) {
    const key = targetKey(noteTarget(path));
    if (findPane(before.layout, key) && !findPane(layout, key)) forgetPlace(path);
  }
});

export function usePlace(
  path: string,
  ready: boolean,
  go: (place: PendingPlace) => void,
  view: EditorView | null,
): void {
  const place = usePlaces((state) => state.places[path]);
  const latest = useRef(go);
  useLayoutEffect(() => {
    latest.current = go;
  });
  useEffect(() => {
    if (!ready || !place || !view) return;
    const current = () => usePlaces.getState().places[path] === place;
    return whenQuiet(
      view,
      () => {
        if (!current()) return;
        put(path, undefined);
        if ("found" in place && place.opening !== askedFor(noteKey(path))) return;
        latest.current(place);
      },
      () => {
        if (current()) forgetPlace(path);
      },
    );
  }, [path, ready, place, view]);
}
