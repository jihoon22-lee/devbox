import { popupOpen } from "../shell/keymap";
import { useLayout } from "../shell/layout";
import { mainWindow } from "../shell/mainWindow";
import { pageVisible } from "../shell/visibility";
import { useToasts } from "../ui";
import { currentSection, quietly, recordPane, showSection } from "./history";
import { composing } from "./input";
import { activePane, closePane, findPane, openPane, type Refusal } from "./layout";
import { homeOf, MOVED } from "./moved";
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

interface Options {
  place?: "tab" | "preview" | "right" | "down";
  beside?: string;
  show?: Show;
  /** `false` leaves an active empty pane as it is. */
  fill?: boolean;
}

function open(target: Target, options: Options): boolean {
  if (!mainWindow()) return false;
  const { beside, show = "focus" } = options;
  let { place = "tab" } = options;
  // A shell or a page is not something the next click should replace.
  if (place === "preview" && (target.kind === "terminal" || target.kind === "page")) place = "tab";
  const seen = show !== "behind";
  // A section without the body would hide what was opened.
  const section = currentSection();
  if (seen && section && !MOVED.has(section)) showSection(homeOf(target));
  if (
    !quietly(() =>
      changeOrWarn((layout) =>
        openPane(layout, target, { place, beside, show: seen, fill: seen && options.fill !== false }),
      ),
    )
  )
    return false;
  if (seen) recordPane();
  if (show === "focus") requestFocus(targetKey(target));
  return true;
}

/** Opens a target at once. `false` outside the main window and over a limit. */
export function openTarget(target: Target, options: Options = {}): boolean {
  const done = open(target, options);
  // A single press only previews: the user is still in the list, and folding it would move the second click.
  if (done && (options.show ?? "focus") === "focus") useLayout.getState().settleList();
  return done;
}

/** Whether something is in front that a target nobody asked for must not disturb. */
export const interrupted = (): boolean => popupOpen() || composing();

/** A target that came unasked. During a popup or a composition the tab the user looks at stays: `false`. */
export function openFromOutside(target: Target): boolean {
  if (!interrupted()) return open(target, {});
  open(target, { show: "behind" });
  return false;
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
