import { useLayoutEffect } from "react";
import { deferredScreen } from "../../ui/deferredScreen";
import { listShown } from "./useNoteList";

const NotesScreen = deferredScreen("노트 목록", async () => (await import("./NotesScreen")).NotesScreen);

export type NotesSearch = {
  path?: string;
  rename?: string;
};
export const notesSearch = (search: Record<string, unknown>): NotesSearch => ({
  ...(typeof search.path === "string" && /\.md$/i.test(search.path) ? { path: search.path } : {}),
  ...(typeof search.rename === "string" && /^[0-9a-f]{1,64}$/.test(search.rename) ? { rename: search.rename } : {}),
});

export function NotesRoute() {
  // Ctrl+N must use the folder revealed from the path bar even while the first import is pending.
  useLayoutEffect(listShown, []);
  return <NotesScreen />;
}
