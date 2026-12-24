import { useDocuments } from "../features/documents/store";
import { recheckDocument } from "../features/documents/useOpenDocument";
import { takePane, takeShell } from "../features/terminal/shownPlaces";
import { popupOpen } from "../shell/keymap";
import { useLayout } from "../shell/layout";
import { mainWindow } from "../shell/mainWindow";
import { pageVisible } from "../shell/visibility";
import { useToasts } from "../ui";
import { closeDocuments, keptForReplace, noteAsked } from "./documents";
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

const closing = () => !mainWindow() || useDocuments.getState().windowClosing;

/** A shell or a page is not something the next click should replace. */
function placeFor(target: Target, place: NonNullable<Options["place"]> = "tab") {
  return place === "preview" && (target.kind === "terminal" || target.kind === "page") ? "tab" : place;
}

/** Whether the target can be opened. Says why not, and changes nothing. */
export function admits(target: Target, { place, seen }: { place?: "preview"; seen: boolean }): boolean {
  if (closing()) return false;
  const how = { place: placeFor(target, place), show: seen, fill: seen };
  const next = openPane(useWorkbench.getState().layout, target, how);
  if (typeof next !== "string") return true;
  useToasts.getState().push({ tone: "warn", ...REFUSALS[next] });
  return false;
}

function open(target: Target, options: Options): boolean {
  if (closing()) return false;
  const { beside, show = "focus" } = options;
  const place = placeFor(target, options.place);
  const seen = show !== "behind";
  // With no tab to spare, the document of the preview tab closes first and the target opens after it.
  if (keptForReplace(target, place, seen, () => void open(target, options))) return true;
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
  // Every opening the user asked for passes here: the pane takes the shell from wherever it is shown.
  // What waits behind, and a return to a tab, do not.
  if (seen && (target.kind === "terminal" || target.kind === "agent")) {
    const pane = findPane(useWorkbench.getState().layout, targetKey(target));
    if (pane && target.kind === "terminal") takeShell(target.id, pane.id);
    else if (pane) takePane(pane.id);
  }
  if (target.kind === "document") {
    recheckDocument(target);
    noteAsked(target);
  }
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
export function openFromOutside(target: Target, place?: Options["place"]): boolean {
  if (!interrupted()) return open(target, { place });
  open(target, { place, show: "behind" });
  return false;
}

export function newTab(): void {
  const { layout } = useWorkbench.getState();
  const tab = layout.tabs.find((tab) => tab.id === layout.active);
  if (tab?.root.kind === "leaf" && tab.root.target.kind === "empty") requestFocus(tab.focused);
  else openTarget({ kind: "empty", id: crypto.randomUUID() });
}

/** Set when the user closed the pane that held the focus and none is left. The body reads and clears it. */
export const emptied = { byUser: false };

/** Takes panes out of the layout, for something the user did. A pane that had the focus passes it on. */
export function dropPanes(keys: string[]): void {
  const held = document.activeElement?.closest("[data-pane-target]")?.getAttribute("data-pane-target");
  const layout = keys.reduce(closePane, useWorkbench.getState().layout);
  const active = activePane(layout);
  const passed = held && keys.includes(held) && active;
  if (held && keys.includes(held) && !active) emptied.byUser = true;
  useWorkbench.setState(passed ? { layout, focus: request(targetKey(active)) } : { layout });
}

/** Closes panes; `false` when one stays. Documents go through the choice of saving first. */
export function closeTargets(keys: string[]): Promise<boolean> {
  if (useDocuments.getState().windowClosing) return Promise.resolve(false);
  const gone = () => keys.every((key) => !findPane(useWorkbench.getState().layout, key));
  const documents = keys.flatMap((key) => {
    const target = findPane(useWorkbench.getState().layout, key)?.target;
    return target?.kind === "document" ? [target] : [];
  });
  const others = keys.filter((key) => !documents.some((target) => targetKey(target) === key));
  // At once without a document: the caller may look at the layout on its next line.
  if (!documents.length) {
    dropPanes(others);
    return Promise.resolve(gone());
  }
  return closeDocuments(documents).then((closed) => {
    // Cancelled: nothing closes.
    if (closed !== CANCELLED) dropPanes(others);
    return gone();
  });
}

/** What `closeDocuments` answers when the user cancelled the choice. */
export const CANCELLED: Set<string> = new Set();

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
