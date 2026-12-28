import { Facet } from "@codemirror/state";
import { create } from "zustand";
import type { linkChange } from "./linkChange";
import { folderOf } from "./notePaths";
import { chosenView, useNoteViews } from "./noteViews";
import { whyLocked } from "./whyLocked";

/** The palette asks the screen of the note `path` for the dialog. */
export const useSubPageAsk = create<{ path?: string }>(() => ({}));
export const askSubPage = (path: string) => useSubPageAsk.setState({ path });

/** The link goes to the cursor, and what is read has none. */
export const NO_CURSOR = "편집이나 원문 보기에서 넣을 수 있습니다.";

/** Why no sub-page can be added to the note now. */
export function whyNoSubPage(path: string): string | undefined {
  return whyLocked(path) ?? (chosenView(useNoteViews.getState(), path) === "read" ? NO_CURSOR : undefined);
}

export const childFolder = (parent: string): string => parent.replace(/\.md$/i, "");

/** The path from the folder of `from`. Only space ( ) < > % \ # ? become %XX; Hangul stays. */
export function relativeLink(from: string, to: string): string {
  const here = folderOf(from).split("/").filter(Boolean);
  const there = to.split("/");
  let same = 0;
  while (same < here.length && same < there.length - 1 && here[same] === there[same]) same += 1;
  const path = [...here.slice(same).map(() => ".."), ...there.slice(same)]
    .join("/")
    .replace(/[ ()<>%\\#?]/g, (c) => `%${c.charCodeAt(0).toString(16).toUpperCase().padStart(2, "0")}`);
  // A colon in the first part would be read as a URL scheme.
  return /^[^/]*:/.test(path) ? `./${path}` : path;
}

const LABEL_CHARS = 200;

/** The daemon's `one_line`. */
export const oneLine = (text: string): string =>
  text
    .split(/[\p{White_Space}\p{Cc}]+/u)
    .filter(Boolean)
    .join(" ");

/** The daemon's rule for the label of `devbox_link`: one line, 200 characters, escaped. */
export const linkLabel = (text: string): string => {
  // Cut before the escaping so that no escape is cut in half.
  return Array.from(oneLine(text))
    .slice(0, LABEL_CHARS)
    .join("")
    .replaceAll("<!-- devbox:", "&lt;!-- devbox:")
    .replaceAll("<!-- /devbox:", "&lt;!-- /devbox:")
    .replace(/[\\`[\]<]/g, "\\$&");
};

/** The note editor provides this even in source view and in the saved state of a hidden tab. */
export const linkPlacement = Facet.define<typeof linkChange, typeof linkChange | undefined>({
  static: true,
  combine: (values) => values[0],
});
