import type { Terminal } from "@xterm/xterm";
import { useLayout } from "../../shell/layout";
import { setTerminalFont } from "../settings/preferences";
import { isShiftEnter, SHIFT_ENTER, terminalKey } from "./keys";

const DEFAULT_SIZE = 13;
interface TerminalActions {
  isDisposed: () => boolean;
  preview: boolean;
  pasteTarget: () => object | undefined;
  /** The attached daemon's tmux is 3.5+; read on each key because the link reattaches. */
  extendedKeys: () => boolean;
  warn: (title: string) => void;
  fitView: () => void;
  search: () => void;
}

/** Install the view's key actions while reading its current renderer lifetime for async clipboard work. */
export function attachTerminalActions(
  term: Terminal,
  { isDisposed, preview, pasteTarget, extendedKeys, warn, fitView, search }: TerminalActions,
): () => void {
  let pendingPastes = 0;
  const paste = async () => {
    // Capture the live attachment on keydown, before yielding to the clipboard.
    const target = pasteTarget();
    if (!target) return warn("터미널에 붙여넣을 수 없습니다");
    pendingPastes++;
    try {
      const text = await navigator.clipboard.readText();
      if (isDisposed()) return;
      if (pasteTarget() !== target) return warn("연결이나 입력 위치가 바뀌어 붙여넣지 않았습니다");
      term.paste(text);
    } catch {
      if (!isDisposed()) warn("클립보드에서 붙여넣지 못했습니다");
    } finally {
      pendingPastes--;
    }
  };
  term.attachCustomKeyEventHandler((event) => {
    if (isDisposed()) return false;
    if (event.type !== "keydown" || event.defaultPrevented) return true;
    // tmux 3.2–3.4 drop CSI u for a program that did not ask for extended keys, so there
    // xterm.js keeps sending Shift+Enter as Enter.
    if (!preview && isShiftEnter(event) && extendedKeys()) {
      // Cancelling the default action keeps the browser from also sending Enter through keypress.
      event.preventDefault();
      event.stopPropagation();
      term.input(SHIFT_ENTER, true);
      return false;
    }
    const action = terminalKey(event, term.hasSelection());
    if (!action) return true;
    event.preventDefault();
    event.stopPropagation();
    if (action === "copy") {
      void Promise.resolve()
        .then(() => {
          if (!isDisposed()) return navigator.clipboard.writeText(term.getSelection());
        })
        .catch(() => warn("클립보드에 복사하지 못했습니다"));
    }
    if (action === "paste" && !preview) void paste();
    if (action === "zoomIn" || action === "zoomOut" || action === "zoomReset") {
      const size =
        action === "zoomReset"
          ? DEFAULT_SIZE
          : Math.min(28, Math.max(9, (term.options.fontSize ?? DEFAULT_SIZE) + (action === "zoomIn" ? 1 : -1)));
      term.options.fontSize = size;
      setTerminalFont(size, false);
      fitView();
    }
    if (action === "search") search();
    if (action === "bottom") useLayout.getState().toggleBottom();
    return false;
  });
  return () => {
    if (pendingPastes) warn("터미널 화면이 닫혀 붙여넣지 않았습니다");
  };
}
