import { useEffect, useMemo, useRef } from "react";
import { useRpcSession } from "../../rpc/RpcProvider";
import { useCommands } from "../../shell/commands";
import { type Binding, useKeymap } from "../../shell/keymap";
import { mainWindow } from "../../shell/mainWindow";
import { activePane } from "../../workbench/layout";
import { useWorkbench } from "../../workbench/store";
import { createNote, openDaily } from "./actions";
import { NotesSession } from "./session";

/** The user is in a note, or in no pane at all with the notes listed. */
function aboutNotes(): boolean {
  const active = activePane(useWorkbench.getState().layout);
  if (active?.kind === "document" && active.root === "vault") return true;
  return !document.activeElement?.closest("[data-pane-target]") && window.location.pathname === "/notes";
}

/**
 * Notes shortcuts and palette commands, plus this window's document session (`NotesSession`).
 * Ctrl+Alt+D opens today's daily note from anywhere in the main window; Ctrl+N makes a note from
 * a note's pane or beside the notes list, outside the editor (the keymap does not pass Ctrl+letter into editors).
 * Ctrl+S is the editor's own CodeMirror keymap.
 */
export function NotesCommands({ navigate }: { navigate: () => void }) {
  const { client } = useRpcSession();
  const latest = useRef({ client, navigate });
  latest.current = { client, navigate };
  const busy = useRef(false);
  const register = useCommands((state) => state.register);
  const actions = useMemo(() => {
    const once = (run: () => Promise<unknown>) => async () => {
      if (busy.current) return;
      busy.current = true;
      try {
        await run();
      } finally {
        busy.current = false;
      }
    };
    return {
      daily: once(async () => {
        if (await openDaily(latest.current.client)) latest.current.navigate();
      }),
      create: once(() => createNote(latest.current.client)),
    };
  }, []);
  const bindings = useMemo<Binding[]>(
    () => [
      {
        id: "notes.daily",
        code: "KeyD",
        ctrl: true,
        alt: true,
        scope: "app",
        label: "일일 기록 열기",
        enabled: mainWindow,
        run: () => void actions.daily(),
      },
      {
        id: "notes.new",
        code: "KeyN",
        ctrl: true,
        scope: "section",
        label: "새 노트",
        enabled: () => mainWindow() && aboutNotes(),
        run: () => void actions.create(),
      },
    ],
    [actions],
  );
  useKeymap(bindings);
  useEffect(() => {
    if (!mainWindow()) return;
    const cleanups = [
      register({
        id: "notes.daily",
        label: "일일 기록 열기",
        keys: ["Ctrl", "Alt", "D"],
        run: () => void actions.daily(),
      }),
      register({
        id: "notes.new",
        label: "새 노트",
        keys: ["Ctrl", "N"],
        run: () =>
          void actions.create().then(() => {
            if (window.location.pathname !== "/notes") latest.current.navigate();
          }),
      }),
    ];
    return () => cleanups.forEach((cleanup) => cleanup());
  }, [register, actions]);
  return <NotesSession />;
}
