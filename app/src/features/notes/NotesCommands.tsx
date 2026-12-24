import { useEffect, useMemo, useRef } from "react";
import type { DocumentMoved } from "../../rpc/gen/rpc";
import { useRpcSession } from "../../rpc/RpcProvider";
import { useCommands } from "../../shell/commands";
import { type Binding, useKeymap } from "../../shell/keymap";
import { mainWindow } from "../../shell/mainWindow";
import { useToasts } from "../../ui";
import { activePane } from "../../workbench/layout";
import { openTarget } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import { createNote, openDaily } from "./actions";
import { noteMemory, useVaultNotes } from "./noteMemory";
import { noteTarget } from "./notePaths";
import { NotesSession } from "./session";
import { askSubPage } from "./subPage";
import { whyLocked } from "./whyLocked";

/** The user is in a note, or in no pane at all with the notes listed. */
function aboutNotes(): boolean {
  const active = activePane(useWorkbench.getState().layout);
  if (active?.kind === "document" && active.root === "vault") return true;
  return !document.activeElement?.closest("[data-pane-target]") && window.location.pathname === "/notes";
}

/** "하위 페이지 추가" in the palette, while the pane in front shows a note. */
function useSubPageCommand(): void {
  const register = useCommands((state) => state.register);
  const note = useWorkbench((state) => {
    const active = activePane(state.layout);
    return active?.kind === "document" && active.root === "vault" ? active.path : undefined;
  });
  useEffect(() => {
    if (!note || !mainWindow()) return;
    return register({
      id: "notes.subPage",
      label: "하위 페이지 추가",
      pane: true,
      run: () => {
        const locked = whyLocked(note);
        if (locked) return void useToasts.getState().push({ tone: "warn", title: locked });
        askSubPage(note);
        // Another page can be in front of the panes.
        openTarget(noteTarget(note));
      },
    });
  }, [note, register]);
}

/** Favourites and recent notes follow what the daemon renamed. Only the main window writes them. */
function useMovedNotes(): void {
  const { client } = useRpcSession();
  const { vault } = useVaultNotes();
  const known = useRef<string>(undefined);
  // Moves that came before the vault was known.
  const waiting = useRef<DocumentMoved[]>([]);
  useEffect(() => {
    if (!mainWindow()) return;
    return client.subscribe(
      "documents.moved",
      (_rev, moved) => {
        if (known.current) noteMemory.moved(known.current, moved.from, moved.to);
        else waiting.current.push(moved);
      },
      () => {},
    );
  }, [client]);
  useEffect(() => {
    known.current = vault;
    if (!vault) return;
    for (const moved of waiting.current.splice(0)) noteMemory.moved(vault, moved.from, moved.to);
  }, [vault]);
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
  useMovedNotes();
  useSubPageCommand();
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
