import { create } from "zustand";
import { useWorkspace } from "../features/projects/workspace";
import { useToasts } from "../ui";
import { importOld, readOld } from "./importOld";
import { emptyLayout, type Layout, type Refusal } from "./layout";
import { decode, encode, SAVED_KEY, UNREADABLE_KEY } from "./saved";
import type { Target } from "./target";

interface Workbench {
  layout: Layout;
  focus?: { key: string; version: number };
  /** The recent tabs as they were when Ctrl+Tab began to go through them. Absent otherwise. */
  cycle?: string[];
}
export const useWorkbench = create<Workbench>(() => ({ layout: emptyLayout() }));

/** Applies a change to the layout and returns why it was refused. No change calls no subscriber. */
export function changeLayout(next: (layout: Layout) => Layout | Refusal): Refusal | undefined {
  const { layout } = useWorkbench.getState();
  const result = next(layout);
  if (typeof result === "string") return result;
  if (result !== layout) useWorkbench.setState({ layout: result });
}

const shellsOnly = (target: Target) => target.kind === "terminal";
let stop: (() => void) | undefined;

/** The saved layout, or else the one of 1.0.5. `keep` is false when saving would lose an unreadable value. */
function load(): { layout: Layout; raw?: string; keep: boolean } {
  let raw: string | null = null;
  try {
    raw = localStorage.getItem(SAVED_KEY);
  } catch {
    // Blocked storage: the layout stays in memory.
  }
  const saved = raw === null ? undefined : decode(raw);
  if (saved) return { layout: saved, raw: raw!, keep: true };
  let keep = true;
  if (raw !== null) {
    try {
      localStorage.setItem(UNREADABLE_KEY, raw);
    } catch {
      keep = false;
    }
    useToasts.getState().push({
      tone: "warn",
      title: "저장한 탭 배치를 읽지 못했습니다",
      body: "셸과 작업은 그대로 있습니다. 목록에서 다시 여세요.",
    });
  }
  return { layout: importOld(readOld()), keep };
}

/** Restores the layout, then saves every change. Called once, in the main window, before the router is made. */
export function startWorkbench(): () => void {
  if (stop) return stop;
  const loaded = load();
  let last = loaded.raw;
  let pending = false;
  const write = () => {
    pending = false;
    if (!loaded.keep) return;
    const only = useWorkspace.getState().enabled ? undefined : shellsOnly;
    const text = encode(useWorkbench.getState().layout, only);
    if (text === last) return;
    try {
      localStorage.setItem(SAVED_KEY, text);
      last = text;
    } catch {
      // Blocked storage: the layout stays in memory.
    }
  };
  const flush = () => {
    if (pending) write();
  };
  useWorkbench.setState({ layout: loaded.layout });
  // The new key is what marks the import as done.
  if (loaded.raw === undefined) write();

  const off = useWorkbench.subscribe((now, before) => {
    if (now.layout === before.layout || pending) return;
    pending = true;
    queueMicrotask(flush);
  });
  const preference = useWorkspace.subscribe((now, before) => {
    if (now.enabled !== before.enabled) write();
  });
  window.addEventListener("pagehide", flush);
  stop = () => {
    flush();
    off();
    preference();
    window.removeEventListener("pagehide", flush);
    stop = undefined;
  };
  return stop;
}

/** For tests: nothing is saved any more and the layout is `layout`, or empty. */
export function resetWorkbench(layout: Layout = emptyLayout()): void {
  stop?.();
  useWorkbench.setState({ layout }, true);
}
