import { useEffect, useMemo } from "react";
import { useCommands } from "../shell/commands";
import { type Binding, popupOpen, useKeymap } from "../shell/keymap";
import { paneToward } from "./geometry";
import { composing } from "./input";
import { KINDS, type PaneKinds } from "./kinds";
import { activateTab, type Edge, focusPane } from "./layout";
import { splitPane } from "./menus";
import { closeTargets, newTab, requestFocus } from "./open";
import { focusRegion, inRegion, regionInUse, watchRegions } from "./regions";
import { changeLayout, useWorkbench } from "./store";

const activeTab = () => {
  const { layout } = useWorkbench.getState();
  return layout.tabs.find((tab) => tab.id === layout.active);
};

function show(id: string, keepRecent = false): void {
  changeLayout((layout) => activateTab(layout, id, keepRecent));
  const tab = activeTab();
  if (tab) requestFocus(tab.focused);
}

/** One step through the recent tabs. Their order stays as it was at the first step, until `settle`. */
function cycle(step: 1 | -1): void {
  const { layout, cycle } = useWorkbench.getState();
  const order = (cycle ?? layout.recent).filter((id) => layout.tabs.some((tab) => tab.id === id));
  if (order.length < 2) return;
  useWorkbench.setState({ cycle: order });
  show(order[(order.indexOf(layout.active!) + step + order.length) % order.length]!, true);
}

/** The tab the cycle stopped on is now the most recent one. */
function settle(): void {
  if (!useWorkbench.getState().cycle) return;
  useWorkbench.setState({ cycle: undefined });
  changeLayout((layout) => (layout.active ? activateTab(layout, layout.active) : layout));
}

function neighbour(step: 1 | -1): void {
  const { tabs, active } = useWorkbench.getState().layout;
  const index = tabs.findIndex((tab) => tab.id === active);
  if (index >= 0 && tabs.length > 1) show(tabs[(index + step + tabs.length) % tabs.length]!.id);
}

function toward(edge: Edge): void {
  const tab = activeTab();
  const key = tab && paneToward(tab.root, tab.focused, edge);
  if (!key) return;
  changeLayout((layout) => focusPane(layout, key));
  requestFocus(key);
}

/** Closes the pane the palette was asked to close, and passes on the focus the user had there. */
function closeFromPalette(key: string): void {
  // The palette has the focus now, so closing sees none in the pane.
  const inPane = regionInUse() === "pane";
  void closeTargets([key]);
  const next = activeTab();
  if (inPane && next) requestFocus(next.focused);
}

/** A palette closes after its command ran and then gives the focus back: a menu opens after that. */
function afterPalette(run: () => void): void {
  setTimeout(() => {
    if (document.getElementById("devbox-command-palette")) afterPalette(run);
    else if (!popupOpen() && !composing()) run();
  });
}

/** Opens the menu the user would get by the menu key, with the focus on what it belongs to. */
function openMenu(focus: HTMLElement, at: Element): void {
  focus.focus({ preventScroll: true });
  const { left, bottom } = at.getBoundingClientRect();
  at.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: left, clientY: bottom }));
}

function openTabMenu(): void {
  const tab = activeTab();
  if (!tab) return;
  const button = document.querySelector<HTMLElement>(`[data-tab-id="${tab.id}"]`);
  if (button) openMenu(button, button);
}

/** A pane alone in its tab has no head and no menu of its own. */
function openPaneMenu(): void {
  const key = activeTab()?.focused;
  const frame = [...document.querySelectorAll<HTMLElement>("[data-pane-target]")].find(
    (node) => node.dataset.paneTarget === key,
  );
  const head = frame?.querySelector(":scope > header");
  if (frame && head) openMenu(frame, head);
  else openTabMenu();
}

interface Action {
  id: string;
  label: string;
  /** The key, when there is one: `KeyboardEvent.code` with `Ctrl`, `Shift` and `Alt` before it. */
  key?: string;
  run: () => void;
  /** What the palette does, when it is not what the key does. */
  command?: () => void;
  everywhere?: boolean;
  enabled?: () => boolean;
}

const KEY_NAMES: Record<string, string> = { ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓" };
const keysOf = (key: string) => key.split("+").map((part) => KEY_NAMES[part] ?? part.replace(/^Key/, ""));

function actions(kinds: PaneKinds): Action[] {
  const onPane = (run: (key: string) => void) => () => {
    const key = activeTab()?.focused;
    if (key) run(key);
  };
  /** The bottom panel's shell gets neither the pane's action nor the key. */
  const guarded = (id: string, label: string, key: string, run: () => void): Action => ({
    id,
    label,
    key,
    command: run,
    run: () => {
      if (!inRegion("bottom")) run();
    },
  });
  const recent = (id: string, label: string, key: string, step: 1 | -1): Action => ({
    id,
    label,
    key,
    everywhere: true,
    run: () => cycle(step),
    // No key is held after a choice in the palette.
    command: () => {
      cycle(step);
      settle();
    },
  });
  const side = (label: string, code: string, edge: Edge): Action => ({
    id: `pane.${edge}`,
    label,
    key: `Ctrl+Alt+${code}`,
    everywhere: true,
    run: () => toward(edge),
  });
  // htop and mc use F6: in a shell it stays theirs.
  const outsideShell = () => !document.activeElement?.closest('[data-keyscope="terminal"]');
  return [
    { id: "pane.newTab", label: "새 탭", run: newTab },
    guarded(
      "pane.splitRight",
      "오른쪽 분할",
      "Ctrl+Shift+KeyE",
      onPane((key) => splitPane(key, "right", kinds)),
    ),
    guarded(
      "pane.splitDown",
      "아래 분할",
      "Ctrl+Shift+KeyD",
      onPane((key) => splitPane(key, "down", kinds)),
    ),
    {
      ...guarded(
        "pane.close",
        "칸 닫기",
        "Ctrl+Shift+KeyW",
        onPane((key) => void closeTargets([key])),
      ),
      command: onPane(closeFromPalette),
    },
    recent("tab.recent", "최근 탭", "Ctrl+Tab", 1),
    recent("tab.recentBack", "이전 최근 탭", "Ctrl+Shift+Tab", -1),
    { id: "tab.left", label: "왼쪽 탭", key: "Ctrl+PageUp", everywhere: true, run: () => neighbour(-1) },
    { id: "tab.right", label: "오른쪽 탭", key: "Ctrl+PageDown", everywhere: true, run: () => neighbour(1) },
    side("왼쪽 칸으로", "ArrowLeft", "left"),
    side("오른쪽 칸으로", "ArrowRight", "right"),
    side("위 칸으로", "ArrowUp", "up"),
    side("아래 칸으로", "ArrowDown", "down"),
    { id: "region.next", label: "다음 영역으로", key: "F6", enabled: outsideShell, run: () => focusRegion(1) },
    {
      id: "region.previous",
      label: "이전 영역으로",
      key: "Shift+F6",
      enabled: outsideShell,
      run: () => focusRegion(-1),
    },
    {
      id: "region.nextAnywhere",
      label: "터미널에서 다음 영역으로",
      key: "Ctrl+F6",
      everywhere: true,
      run: () => focusRegion(1),
    },
    {
      id: "region.previousAnywhere",
      label: "터미널에서 이전 영역으로",
      key: "Ctrl+Shift+F6",
      everywhere: true,
      run: () => focusRegion(-1),
    },
    { id: "pane.menu", label: "칸 메뉴 열기", run: () => afterPalette(openPaneMenu) },
    { id: "tab.menu", label: "탭 메뉴 열기", run: () => afterPalette(openTabMenu) },
  ];
}

function binding({ id, label, key, run, everywhere, enabled }: Action & { key: string }): Binding {
  const parts = key.split("+");
  const code = parts.pop()!;
  return {
    id,
    label,
    code,
    ctrl: parts.includes("Ctrl"),
    shift: parts.includes("Shift"),
    alt: parts.includes("Alt"),
    scope: "app",
    everywhere,
    enabled,
    run,
  };
}

/** The keys and commands of the panes and tabs. Only the body has them: without it they mean nothing. */
export function PaneCommands({ kinds = KINDS }: { kinds?: PaneKinds }) {
  const all = useMemo(() => actions(kinds), [kinds]);
  const bindings = useMemo(
    () => all.filter((action): action is Action & { key: string } => !!action.key).map(binding),
    [all],
  );
  useKeymap(bindings);
  const register = useCommands((state) => state.register);
  useEffect(() => {
    const cleanups = all.map(({ id, label, key, run, command }) =>
      register({ id, label, keys: key ? keysOf(key) : undefined, pane: true, run: command ?? run }),
    );
    return () => {
      for (const cleanup of cleanups) cleanup();
    };
  }, [all, register]);
  useEffect(watchRegions, []);
  useEffect(() => {
    const released = (event: KeyboardEvent) => {
      if (event.key === "Control") settle();
    };
    window.addEventListener("keyup", released, true);
    // Not captured: only the window's own loss of the focus, where the release is never seen.
    window.addEventListener("blur", settle);
    return () => {
      window.removeEventListener("keyup", released, true);
      window.removeEventListener("blur", settle);
      settle();
    };
  }, []);
  return null;
}
