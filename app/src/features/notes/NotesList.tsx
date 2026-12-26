import { CalendarDays, FilePlus } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useRpcSession } from "../../rpc/RpcProvider";
import { IconButton, Tabs } from "../../ui";
import { ActivityView } from "../activity/ActivityView";
import { createNote, openDaily } from "./actions";
import { CreateFromTemplate } from "./CreateFromTemplate";
import { CreateDatabase } from "./database/CreateDatabase";
import { NewNoteMenu } from "./NewNoteMenu";
import { NoteResults, NoteSearch } from "./NoteSearch";
import { NoteTree } from "./NoteTree";
import s from "./notes.module.css";
import { TagList } from "./TagList";
import { listShown, useNoteList } from "./useNoteList";

const TABS = [
  { id: "folders", label: "폴더" },
  { id: "tags", label: "태그" },
  { id: "activity", label: "활동" },
];

/** The notes section list: the find box, then the folder tree, tags and activity tabs, or what was found. */
export function NotesList() {
  const { client } = useRpcSession();
  const tab = useNoteList((state) => state.tab);
  const finding = useNoteList((state) => !!state.query.trim());
  const body = useRef<HTMLDivElement>(null);
  // Held here: the tree, which also asks for it, leaves the screen when it cannot be read.
  const [templateIn, setTemplateIn] = useState<string | null>(null);
  const [databaseIn, setDatabaseIn] = useState<string>();
  useEffect(listShown, []);
  return (
    <div className={s.list}>
      <NoteSearch onDown={() => body.current?.querySelector<HTMLElement>("[data-note]")?.focus()} />
      <Tabs
        items={TABS}
        active={tab}
        onSelect={(id) => useNoteList.setState({ tab: id as typeof tab })}
        label="노트 목록 보기"
        actions={
          <>
            <IconButton
              label="새 노트"
              shortcut={["Ctrl", "N"]}
              icon={<FilePlus size={16} />}
              onClick={() => void createNote(client)}
            />
            <NewNoteMenu onDatabase={setDatabaseIn} onTemplate={setTemplateIn} />
            <IconButton
              label="일일 기록"
              shortcut={["Ctrl", "Alt", "D"]}
              icon={<CalendarDays size={16} />}
              onClick={() => void openDaily(client)}
            />
          </>
        }
      />
      <div ref={body} className={s.listBody} role="tabpanel" aria-label={TABS.find((t) => t.id === tab)?.label}>
        {finding ? (
          <NoteResults />
        ) : (
          <>
            {tab === "folders" && <NoteTree onDatabase={setDatabaseIn} onTemplate={setTemplateIn} />}
            {tab === "tags" && <TagList />}
            {tab === "activity" && <ActivityView />}
          </>
        )}
      </div>
      {databaseIn !== undefined && <CreateDatabase folder={databaseIn} onClose={() => setDatabaseIn(undefined)} />}
      <CreateFromTemplate folder={templateIn} onClose={() => setTemplateIn(null)} />
    </div>
  );
}
