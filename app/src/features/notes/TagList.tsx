import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { EmptyState } from "../../ui";
import { NotesErrorState } from "./NotesErrorState";
import s from "./notes.module.css";
import { TaggedNotes } from "./TaggedNotes";
import { useNoteList } from "./useNoteList";

/** Tags in the vault with how many notes carry each (`notes.tags`); a pressed one lists them. */
export function TagList() {
  const tag = useNoteList((state) => state.tag);
  // Here, so that the one subscription stays while the list and a tag's notes take turns.
  useTopicInvalidation("notes.changed", [["notes.tags"], ["notes.with_tag"]]);
  return tag === undefined ? <Tags /> : <TaggedNotes tag={tag} />;
}

function Tags() {
  const tags = useRpcQuery("notes.tags", {});
  if (tags.error) return <NotesErrorState error={tags.error} retry={() => void tags.refetch()} />;
  if (tags.data && !tags.data.items.length)
    return <EmptyState title="태그가 없습니다" body="노트 frontmatter의 tags에 적은 태그가 여기에 보입니다." />;
  return (
    <ul className={`${s.tags} ${s.scroll}`} aria-label="태그">
      {tags.data?.items.map((item) => (
        <li key={item.tag}>
          <button
            type="button"
            className={s.treeButton}
            aria-label={`#${item.tag} ${item.count}`}
            onClick={() => useNoteList.setState({ tag: item.tag })}
          >
            <span className={s.treeLabel}>#{item.tag}</span>
            <span className={s.count}>{item.count}</span>
          </button>
        </li>
      ))}
      {tags.data?.truncated && <li className={s.notice}>태그가 많아 앞의 256개만 보입니다.</li>}
    </ul>
  );
}
