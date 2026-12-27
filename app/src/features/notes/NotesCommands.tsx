import { useEffect, useMemo, useRef, useState } from "react";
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
import { askBlockMenu, askInsert, whyNoBlockMenu } from "./blockRequests";
import { CreateDatabase } from "./database/CreateDatabase";
import { askRelated } from "./linkRelated";
import { noteMemory, useVaultNotes } from "./noteMemory";
import { whyNotView } from "./noteMode";
import { noteTarget } from "./notePaths";
import { moveNoteViews, NOTE_MODES, type NoteMode, useNoteViews } from "./noteViews";
import { SendToNote } from "./SendToNoteDialog";
import { NotesSession } from "./session";
import { askSubPage, whyNoSubPage } from "./subPage";
import { newNoteFolder } from "./useNoteList";

const VIEW_LABELS: Record<NoteMode, string> = {
  edit: "노트: 편집으로 보기",
  source: "노트: 원문으로 보기",
  read: "노트: 읽기로 보기",
};

/** The user is in a note, or in no pane at all with the notes listed. */
function aboutNotes(): boolean {
  const active = activePane(useWorkbench.getState().layout);
  if (active?.kind === "document" && active.root === "vault") return true;
  return !document.activeElement?.closest("[data-pane-target]") && window.location.pathname === "/notes";
}

/** What the palette has for the note in the pane in front: its views, its block menu and what is put into it. */
function useNoteCommands(): void {
  const { client } = useRpcSession();
  const register = useCommands((state) => state.register);
  const note = useWorkbench((state) => {
    const active = activePane(state.layout);
    return active?.kind === "document" && active.root === "vault" ? active.path : undefined;
  });
  useEffect(() => {
    if (!note || !mainWindow()) return;
    /** `run` unless there is a reason not to. Looking at a note another way keeps a temporary tab temporary. */
    const command = (
      id: string,
      label: string,
      why: () => string | undefined,
      run: () => void,
      place: "tab" | "preview" = "preview",
    ) =>
      register({
        id,
        label,
        pane: true,
        run: () => {
          const reason = why();
          if (reason) return void useToasts.getState().push({ tone: "warn", title: reason });
          run();
          // Another page can be in front of the panes.
          openTarget(noteTarget(note), { place });
        },
      });
    const { getState } = useNoteViews;
    const cleanups = [
      command(
        "notes.subPage",
        "하위 페이지 추가",
        () => whyNoSubPage(note),
        () => askSubPage(note),
        "tab",
      ),
      command(
        "notes.related",
        "관련 작업 연결",
        () => whyNoSubPage(note),
        () => askRelated(note),
        "tab",
      ),
      command(
        "notes.blockMenu",
        "노트: 블록 메뉴",
        () => whyNoBlockMenu(note),
        () => askBlockMenu(note),
      ),
      command(
        "notes.insertBlock",
        "노트: 블록 넣기",
        () => whyNoBlockMenu(note),
        () => askInsert(note),
      ),
      ...NOTE_MODES.map((mode) =>
        command(
          `notes.view.${mode}`,
          VIEW_LABELS[mode],
          () => whyNotView(note, mode, client.state === "ready"),
          () => getState().choose(note, mode),
        ),
      ),
      command(
        "notes.wide",
        "노트: 넓게 보기",
        () => undefined,
        () => getState().setWide(!getState().wide),
      ),
    ];
    return () => cleanups.forEach((cleanup) => cleanup());
  }, [client, note, register]);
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

/** The views of notes that are not open follow a rename, in every window. */
function useMovedViews(): void {
  const { client } = useRpcSession();
  useEffect(
    () =>
      client.subscribe(
        "documents.moved",
        (_rev, { from, to }) => moveNoteViews(from, to),
        () => {},
      ),
    [client],
  );
}

/**
 * Notes shortcuts and palette commands, plus this window's document session (`NotesSession`) and its
 * window "노트로 보내기".
 * Ctrl+Alt+D opens today's daily note from anywhere in the main window; Ctrl+N makes a note from
 * a note's pane or beside the notes list, outside the editor (the keymap does not pass Ctrl+letter into editors).
 * Ctrl+S is the editor's own CodeMirror keymap.
 */
export function NotesCommands({ navigate }: { navigate: () => void }) {
  const { client } = useRpcSession();
  const [databaseIn, setDatabaseIn] = useState<string>();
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
  useMovedViews();
  useNoteCommands();
  useEffect(() => {
    if (!mainWindow()) return;
    const cleanups = [
      register({
        id: "notes.daily",
        label: "일일 기록 열기",
        keys: ["Ctrl", "Alt", "D"],
        run: () => void actions.daily(),
      }),
      register({ id: "notes.newDatabase", label: "노트: 새 데이터베이스", run: () => setDatabaseIn(newNoteFolder()) }),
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
  return (
    <>
      <NotesSession />
      <SendToNote />
      {databaseIn !== undefined && (
        <CreateDatabase
          folder={databaseIn}
          onOpened={() => {
            if (window.location.pathname !== "/notes") latest.current.navigate();
          }}
          onClose={() => setDatabaseIn(undefined)}
        />
      )}
    </>
  );
}
