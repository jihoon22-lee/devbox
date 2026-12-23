import { useEffect, useRef } from "react";
import { useCommands } from "../../shell/commands";
import { useToasts } from "../../ui";
import { scopeOf, useCurrentProject } from "../projects/store";
import { pushCreateFailure } from "./createFailure";
import { useTerminalFocus } from "./focus";
import { openPopout } from "./popout";
import { activeSession, openTab, scopeKey, useTerminalLayout } from "./store";
import { useCreateSession } from "./useSessions";

export function TerminalCommands({ navigate }: { navigate: () => void }) {
  const create = useCreateSession();
  const actions = useRef({ create, navigate });
  actions.current = { create, navigate };
  const busy = useRef(false);
  const register = useCommands((state) => state.register);
  useEffect(() => {
    const newTerminal = async () => {
      if (busy.current) return;
      busy.current = true;
      const scope = scopeOf(useCurrentProject.getState()),
        project = scopeKey(scope);
      const target = activeSession(project);
      try {
        const session = await actions.current.create({
          projectId: scope.kind === "project" ? scope.id : null,
          cwd: target ? (useTerminalFocus.getState().cwd[target] ?? null) : null,
          title: null,
          command: null,
          attachZellij: null,
        });
        useTerminalLayout.getState().update(project, (layout) => openTab(layout, session.id));
        useTerminalFocus.getState().focus(project, session.id);
        actions.current.navigate();
      } catch (error) {
        pushCreateFailure(error);
      } finally {
        busy.current = false;
      }
    };
    const cleanups = [
      register({ id: "term.new", label: "새 터미널", keys: ["Ctrl", "Shift", "T"], run: () => void newTerminal() }),
      register({
        id: "term.popout",
        label: "터미널을 새 창으로",
        run: () => {
          const id = activeSession(scopeKey(scopeOf(useCurrentProject.getState())));
          if (!id) {
            useToasts.getState().push({ tone: "info", title: "먼저 터미널을 여세요" });
            return;
          }
          void openPopout("terminal", id).catch(() =>
            useToasts.getState().push({ tone: "danger", title: "새 창을 열지 못했습니다" }),
          );
        },
      }),
    ];
    return () => cleanups.forEach((cleanup) => cleanup());
  }, [register]);
  return null;
}
