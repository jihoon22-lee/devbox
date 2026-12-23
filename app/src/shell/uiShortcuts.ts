import { setUiScale } from "../features/settings/preferences";

export { restoreUiScale, setUiScale } from "../features/settings/preferences";

import { useToasts } from "../ui/Toast";
import type { Binding } from "./keymap";
import { useLayout } from "./layout";
import { openMain } from "./openMain";
import { activeSource } from "./startSource";

function textFocus() {
  return !!document.activeElement?.closest(
    'input, textarea, select, [contenteditable]:not([contenteditable="false"]), [data-keyscope="terminal"], [data-keyscope="editor"]',
  );
}
function zoomFocus() {
  return !!document.activeElement?.closest('[data-keyscope="terminal"], [data-keyscope="editor"]');
}
function zoom(delta: number) {
  setUiScale((Number(document.documentElement.style.zoom) || 1) + delta);
}
/** A popout cannot create a shell: it asks the main window, with the folder it shows. Not the capture window. */
function popoutBindings(label: string): Binding[] {
  if (label === "main" || label.startsWith("popout-capture-")) return [];
  return [
    {
      id: "term.new",
      code: "KeyT",
      ctrl: true,
      shift: true,
      scope: "app",
      label: "새 터미널",
      run: () => openMain({ newTerminal: activeSource() ?? null }),
    },
  ];
}
export function uiBindings(label = "main"): Binding[] {
  return [
    ...popoutBindings(label),
    {
      id: "layout.list",
      code: "KeyB",
      ctrl: true,
      shift: true,
      scope: "app",
      label: "목록 접기·펴기",
      run: () => useLayout.getState().toggleList(),
    },
    {
      id: "layout.bottom",
      code: "Backquote",
      ctrl: true,
      scope: "app",
      label: "하단 패널",
      run: () => useLayout.getState().toggleBottom(),
    },
    {
      id: "ui.zoomIn",
      code: "Equal",
      ctrl: true,
      scope: "app",
      label: "화면 확대",
      enabled: () => !zoomFocus(),
      run: () => zoom(0.1),
    },
    {
      id: "ui.zoomOut",
      code: "Minus",
      ctrl: true,
      scope: "app",
      label: "화면 축소",
      enabled: () => !zoomFocus(),
      run: () => zoom(-0.1),
    },
    {
      id: "ui.zoomReset",
      code: "Digit0",
      ctrl: true,
      scope: "app",
      label: "화면 배율 초기화",
      enabled: () => !zoomFocus(),
      run: () => setUiScale(1),
    },
    {
      id: "toast.undo",
      code: "KeyZ",
      ctrl: true,
      scope: "app",
      label: "최근 알림 되돌리기",
      enabled: () => !textFocus() && useToasts.getState().items.some((t) => t.undo && Date.now() < t.expiresAt),
      run: () => {
        useToasts.getState().undoLatest();
      },
    },
  ];
}
