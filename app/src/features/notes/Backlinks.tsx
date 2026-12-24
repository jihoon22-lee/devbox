import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { NotesErrorState } from "./NotesErrorState";
import s from "./notes.module.css";
import { PanelSection, type SectionFold } from "./PanelSection";

/** Notes that link here (`notes.backlinks`); choosing one opens it. */
export function Backlinks({ path, onOpen, ...fold }: SectionFold & { path: string; onOpen(path: string): void }) {
  useTopicInvalidation("notes.changed", [["notes.backlinks"]]);
  const links = useRpcQuery("notes.backlinks", { path });
  return (
    <PanelSection as="aside" name="백링크" count={links.data?.items.length} {...fold}>
      <div className={s.sectionBody}>
        {links.error && <NotesErrorState error={links.error} retry={() => void links.refetch()} />}
        {links.data && !links.data.items.length && <p className={s.notice}>이 노트를 가리키는 노트가 없습니다.</p>}
        <ul>
          {links.data?.items.map((item) => (
            <li key={`${item.src}:${item.line}:${item.fromUtf16}`}>
              <button type="button" className={s.linkButton} onClick={() => onOpen(item.src)}>
                {item.title || item.src}
                <span className={s.count}>{item.line}줄</span>
              </button>
            </li>
          ))}
        </ul>
        {links.data?.truncated && <p className={s.notice}>앞의 256개만 보입니다.</p>}
      </div>
    </PanelSection>
  );
}
