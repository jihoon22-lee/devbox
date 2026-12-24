import { useEffect, useLayoutEffect, useRef } from "react";
import { create } from "zustand";
import { findPane } from "../../workbench/layout";
import { useWorkbench } from "../../workbench/store";
import { targetKey } from "../../workbench/target";
import { noteTarget } from "./notePaths";

/** "This place of this note": a heading by name, or a position in the note's text. */
export type Place = { heading: string } | { at: number };

/** What still waits for its note to show, by path. */
export const usePlaces = create<{ places: Readonly<Record<string, Place>> }>()(() => ({ places: {} }));

function put(path: string, place: Place | undefined): void {
  usePlaces.setState(({ places }) => {
    const next = { ...places };
    if (place) next[path] = place;
    else delete next[path];
    return { places: next };
  });
}

/** Asks the screen of the note `path`, shown now or later, to go there. */
export function requestPlace(path: string, place: Place): void {
  put(path, place);
}
/** A later opening of the note without a place must not go to an old one. */
export function forgetPlace(path: string): void {
  if (usePlaces.getState().places[path]) put(path, undefined);
}

// A pane closed or replaced before its note showed takes the waiting place with it.
useWorkbench.subscribe(({ layout }, before) => {
  if (layout === before.layout) return;
  for (const path of Object.keys(usePlaces.getState().places)) {
    const key = targetKey(noteTarget(path));
    if (findPane(before.layout, key) && !findPane(layout, key)) forgetPlace(path);
  }
});

export function usePlace(path: string, ready: boolean, go: (place: Place) => void): void {
  const place = usePlaces((state) => state.places[path]);
  const latest = useRef(go);
  useLayoutEffect(() => {
    latest.current = go;
  });
  useEffect(() => {
    if (!ready || !place || usePlaces.getState().places[path] !== place) return;
    put(path, undefined);
    latest.current(place);
  }, [path, ready, place]);
}
