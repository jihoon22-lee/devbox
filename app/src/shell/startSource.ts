import { useEffect } from "react";

/** What a new shell takes its folder from: a shell to ask, or a folder itself. */
export type StartSource = { kind: "terminal"; id: string } | { kind: "folder"; path: string };
type Area = "page" | "bottom";

// One window per module, so this is per window. Popouts mark no area and stay on the page.
const sources: Partial<Record<Area, { source: StartSource }>> = {};
let area: Area = "page";

/** Offers the source while the caller is mounted and has one. */
export function useStartSource(at: Area, source: StartSource | undefined): void {
  const kind = source?.kind;
  const value = source?.kind === "terminal" ? source.id : source?.path;
  useEffect(() => {
    if (!kind || value === undefined) return;
    const owned = { source: kind === "terminal" ? { kind, id: value } : { kind, path: value } };
    sources[at] = owned;
    return () => {
      if (sources[at] !== owned) return;
      delete sources[at];
      // A later bottom shell must be focused before it counts.
      if (at === "bottom") area = "page";
    };
  }, [at, kind, value]);
}

export function activeSource(): StartSource | undefined {
  return ((area === "bottom" && sources.bottom) || sources.page)?.source;
}

/** The source of the page alone: the bottom shell never counts. */
export function pageSource(): StartSource | undefined {
  return sources.page?.source;
}

/** Remembers the `data-start-area` last focused; unmarked places (top bar, dialogs) leave it. */
export function useStartArea(section: string): void {
  useEffect(() => {
    const remember = (event: FocusEvent) => {
      const marked = (event.target as Element).closest?.("[data-start-area]");
      if (marked) area = marked.getAttribute("data-start-area") === "bottom" ? "bottom" : "page";
    };
    document.addEventListener("focusin", remember);
    return () => document.removeEventListener("focusin", remember);
  }, []);
  // biome-ignore lint/correctness/useExhaustiveDependencies: a change of section is the trigger.
  useEffect(() => {
    if (!document.activeElement?.closest('[data-start-area="bottom"]')) area = "page";
  }, [section]);
}

/** The folder that holds `file`, a path relative to the absolute folder `base`. */
export function folderSource(base: string | undefined, file: string | undefined): StartSource | undefined {
  if (!base || !file) return;
  const parent = file.split("/").slice(0, -1).join("/");
  const root = base.replace(/\/+$/, "");
  return { kind: "folder", path: (parent ? `${root}/${parent}` : root) || "/" };
}

/** For a source that crossed a window boundary: `null` is "none", `undefined` is not a source. */
export function parseStartSource(value: unknown): StartSource | null | undefined {
  if (value === null) return null;
  if (typeof value !== "object") return;
  const { kind, id, path } = value as Record<string, unknown>;
  if (kind === "terminal" && typeof id === "string" && /^[A-Za-z0-9_-]{1,64}$/.test(id)) return { kind, id };
  if (kind === "folder" && typeof path === "string" && path.length <= 4096 && /^\/\P{Cc}*$/u.test(path))
    return { kind, path };
}
