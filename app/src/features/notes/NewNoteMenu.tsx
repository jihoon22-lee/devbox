import { ChevronDown } from "lucide-react";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button, Menu } from "../../ui";
import { createNote } from "./actions";
import { newNoteFolder, useNoteList } from "./useNoteList";

/** The other places and ways for a new note, beside [새 노트]. */
export function NewNoteMenu({ onTemplate }: { onTemplate(folder: string): void }) {
  const { client } = useRpcSession();
  const chosen = useNoteList(() => newNoteFolder());
  return (
    <Menu
      trigger={
        <Button size="sm" variant="ghost" aria-label="새 노트 메뉴">
          <ChevronDown size={14} aria-hidden="true" />
        </Button>
      }
      items={[
        { label: "보관함 맨 위에 새 노트", onSelect: () => void createNote(client, "") },
        ...(chosen ? [{ label: `"${chosen}"에 새 노트`, onSelect: () => void createNote(client, chosen) }] : []),
        { label: "템플릿으로 만들기…", afterClose: true, onSelect: () => onTemplate(newNoteFolder()) },
      ]}
    />
  );
}
