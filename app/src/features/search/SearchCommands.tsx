import { useEffect, useMemo } from "react";
import { useCommands } from "../../shell/commands";
import { useKeymap } from "../../shell/keymap";
import { openTarget } from "../../workbench/open";
export const terminalFocused = () => !!document.activeElement?.closest('[data-keyscope="terminal"]');
/** The pane takes the focus to its search field. */
export const openSearch = (): boolean => openTarget({ kind: "page", name: "search" });
export function SearchCommands() {
  const register = useCommands((state) => state.register);
  const bindings = useMemo(
    () => [
      {
        id: "search.open",
        code: "KeyF",
        ctrl: true,
        shift: true,
        scope: "app" as const,
        label: "통합 검색",
        enabled: () => !terminalFocused(),
        run: () => void openSearch(),
      },
    ],
    [],
  );
  useKeymap(bindings);
  useEffect(
    () =>
      register({ id: "search.open", label: "통합 검색", keys: ["Ctrl", "Shift", "F"], run: () => void openSearch() }),
    [register],
  );
  return null;
}
