import { useEffect, useMemo } from "react";
import { openSettings } from "../features/settings/open";
import { goSection } from "../workbench/history";
import { useCommands } from "./commands";
import { type Binding, OPEN_POPUP, useKeymap } from "./keymap";
import type { openMain } from "./openMain";
import type { buildRouter } from "./router";
import { SECTIONS } from "./sections";
import { uiBindings } from "./uiShortcuts";

/** The window's keys, its mouse side buttons and the commands that repeat them. */
export function useShellKeys({
  label,
  router,
  forward,
  showPalette,
  openProjects,
}: {
  label: string;
  router: ReturnType<typeof buildRouter>;
  forward: typeof openMain | undefined;
  showPalette: () => void;
  openProjects: (open: boolean) => void;
}) {
  const bindings = useMemo<Binding[]>(
    () => [
      ...uiBindings(label),
      ...SECTIONS.map((section) => ({
        id: `go.${section.path}`,
        code: `Digit${section.digit}`,
        ctrl: true,
        scope: "app" as const,
        label: `${section.label} 열기`,
        run: () => (forward ? forward(`go.${section.path}`) : goSection(section.path)),
      })),
      {
        id: "palette",
        code: "KeyP",
        ctrl: true,
        shift: true,
        scope: "app",
        label: "명령 팔레트",
        run: showPalette,
      },
      {
        id: "projects.open",
        code: "KeyO",
        ctrl: true,
        shift: true,
        scope: "app",
        label: "프로젝트 전환",
        run: () => (forward ? forward("projects.open") : openProjects(true)),
      },
      { id: "palette.f1", code: "F1", scope: "app", label: "명령 팔레트", run: showPalette },
      { id: "palette.k", code: "KeyK", ctrl: true, scope: "app", label: "명령 팔레트", run: showPalette },
      { id: "nav.back", code: "ArrowLeft", alt: true, scope: "app", label: "뒤로", run: () => router.history.back() },
      {
        id: "nav.forward",
        code: "ArrowRight",
        alt: true,
        scope: "app",
        label: "앞으로",
        run: () => router.history.forward(),
      },
    ],
    [router, forward, showPalette, openProjects, label],
  );
  useKeymap(bindings);
  useEffect(() => {
    const onMouse = (event: MouseEvent) => {
      if (event.defaultPrevented || document.querySelector(OPEN_POPUP)) return;
      if (event.button !== 3 && event.button !== 4) return;
      event.preventDefault();
      if (event.button === 3) router.history.back();
      else router.history.forward();
    };
    window.addEventListener("mouseup", onMouse);
    return () => window.removeEventListener("mouseup", onMouse);
  }, [router]);
  const register = useCommands((state) => state.register);
  useEffect(() => {
    const cleanups = bindings
      .filter((binding) => !binding.id.startsWith("palette."))
      .map((binding) =>
        register({
          id: binding.id,
          label: binding.label,
          keys: [
            ...(binding.ctrl ? ["Ctrl"] : []),
            ...(binding.shift ? ["Shift"] : []),
            ...(binding.alt ? ["Alt"] : []),
            ({ Backquote: "`", Equal: "=", Minus: "-" } as Record<string, string>)[binding.code] ??
              binding.code.replace(/^(Key|Digit)/, ""),
          ],
          run: binding.run,
        }),
      );
    cleanups.push(register({ id: "settings.open", label: "설정 열기", run: () => openSettings("general") }));
    return () => cleanups.forEach((cleanup) => cleanup());
  }, [bindings, register]);
}
