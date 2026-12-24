/** What can be put into an instruction while it is written: commands, and files. Knows nothing of the editor. */

export interface Suggestion {
  label: string;
  detail?: string;
  /** What is written in place of the word. */
  insert: string;
  /** The word is marked as the command of this name. */
  command?: string;
}
export interface Found {
  items: Suggestion[];
  /** What the line under the box says. */
  note?: string;
}
export interface SuggestSource {
  id: "command" | "path";
  /**
   * Of the line with the cursor, `first` if it is the first one: the word to find something for, as places in
   * the line, and what to look for. Nothing where this source has no part.
   */
  at(line: { before: string; after: string; first: boolean }): { from: number; to: number; query: string } | undefined;
  /** Nothing for an answer that is late or of a task that was left: it is dropped. */
  find(query: string): Found | Promise<Found | undefined>;
}
/** The last search, as long as the cursor is in its word. Without `found` it goes on. */
export interface SuggestNow {
  source: SuggestSource["id"];
  query: string;
  found?: Found;
}
