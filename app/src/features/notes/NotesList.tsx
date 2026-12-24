import { CalendarDays, FilePlus } from "lucide-react";
import { useEffect } from "react";
import { useRpcSession } from "../../rpc/RpcProvider";
import { IconButton, Tabs } from "../../ui";
import { ActivityView } from "../activity/ActivityView";
import { createNote, openDaily } from "./actions";
import { NoteTree } from "./NoteTree";
import s from "./notes.module.css";
import { TagList } from "./TagList";
import { listShown, useNoteList } from "./useNoteList";

const TABS = [
  { id: "folders", label: "폴더" },
  { id: "tags", label: "태그" },
  { id: "activity", label: "활동" },
];

/** The notes section list: folder tree, tags and the activity tab (filled by the activity views). */
export function NotesList() {
  const { client } = useRpcSession();
  const tab = useNoteList((state) => state.tab);
  useEffect(listShown, []);
  return (
    <div className={s.list}>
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
            <IconButton
              label="일일 기록"
              shortcut={["Ctrl", "Alt", "D"]}
              icon={<CalendarDays size={16} />}
              onClick={() => void openDaily(client)}
            />
          </>
        }
      />
      <div className={s.listBody} role="tabpanel" aria-label={TABS.find((t) => t.id === tab)?.label}>
        {tab === "folders" && <NoteTree />}
        {tab === "tags" && <TagList />}
        {tab === "activity" && <ActivityView />}
      </div>
    </div>
  );
}
