import { mainWindow } from "../shell/mainWindow";
import { pageVisible } from "../shell/visibility";
import { useToasts } from "../ui";
import { activePane, closePane, findPane, openPane, type Refusal } from "./layout";
import { changeLayout, useWorkbench } from "./store";
import { type Target, targetKey } from "./target";

/** Seen and focused, seen only, or the tab the user looks at stays. */
export type Show = "focus" | "visible" | "behind";

let version = 0;
const request = (key: string) => ({ key, version: ++version });
/** Asks the pane `key` to take the focus. Only something the user just did calls this. */
export function requestFocus(key: string): void {
  useWorkbench.setState({ focus: request(key) });
}

const REFUSALS: Record<Refusal, { title: string; body: string }> = {
  tabs: { title: "탭을 더 열 수 없습니다", body: "쓰지 않는 탭을 닫으세요." },
  panes: { title: "칸을 더 열 수 없습니다", body: "쓰지 않는 칸을 닫으세요." },
};

/** A change of the layout that says why it was refused. */
export function changeOrWarn(next: Parameters<typeof changeLayout>[0]): boolean {
  const refusal = changeLayout(next);
  if (refusal) useToasts.getState().push({ tone: "warn", ...REFUSALS[refusal] });
  return !refusal;
}

/** Opens a target at once. `false` outside the main window and over a limit. */
export function openTarget(
  target: Target,
  options: { place?: "tab" | "preview" | "right" | "down"; beside?: string; show?: Show } = {},
): boolean {
  if (!mainWindow()) return false;
  const { beside, show = "focus" } = options;
  let { place = "tab" } = options;
  // A shell or a page is not something the next click should replace.
  if (place === "preview" && (target.kind === "terminal" || target.kind === "page")) place = "tab";
  const seen = show !== "behind";
  if (!changeOrWarn((layout) => openPane(layout, target, { place, beside, show: seen, fill: seen }))) return false;
  if (show === "focus") requestFocus(targetKey(target));
  return true;
}

export function newTab(): void {
  const { layout } = useWorkbench.getState();
  const tab = layout.tabs.find((tab) => tab.id === layout.active);
  if (tab?.root.kind === "leaf" && tab.root.target.kind === "empty") requestFocus(tab.focused);
  else openTarget({ kind: "empty", id: crypto.randomUUID() });
}

/** Closes panes; `false` when one stays. A pane that had the focus passes it on. */
export function closeTargets(keys: string[]): Promise<boolean> {
  const held = document.activeElement?.closest("[data-pane-target]")?.getAttribute("data-pane-target");
  const layout = keys.reduce(closePane, useWorkbench.getState().layout);
  const active = activePane(layout);
  const passed = held && keys.includes(held) && active;
  useWorkbench.setState(passed ? { layout, focus: request(targetKey(active)) } : { layout });
  return Promise.resolve(keys.every((key) => !findPane(layout, key)));
}

let bodies = 0;
/** The body says it is drawn; the result takes that back. */
export function bodyDrawn(): () => void {
  bodies += 1;
  return () => {
    bodies -= 1;
  };
}

export function isPaneVisible(key: string): boolean {
  const { layout } = useWorkbench.getState();
  const pane = findPane(layout, key);
  return bodies > 0 && !!pane && pane.tab.id === layout.active && pageVisible();
}
