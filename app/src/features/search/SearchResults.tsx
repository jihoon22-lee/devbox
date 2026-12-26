import type { SearchHit } from "../../rpc/gen/rpc";
import { Marked } from "../../ui/Marked";
import s from "./search.module.css";
import { hitKey, projectOf } from "./searchChunk";
import type { SearchGroups } from "./useSearchStream";

const names = { notes: "노트", files: "파일 이름", code: "코드" } as const;
export function SearchResults({
  groups,
  selected,
  projectName,
  onSelect,
}: {
  groups: SearchGroups;
  selected?: string;
  projectName(id: string): string;
  onSelect(hit: SearchHit): void;
}) {
  return (
    <div className={s.results}>
      {(["notes", "files", "code"] as const).map(
        (scope) =>
          groups[scope].length > 0 && (
            <section key={scope} aria-label={`${names[scope]} 검색 결과`}>
              <h3>
                {names[scope]} · {groups[scope].length}
              </h3>
              {groups[scope].map((hit) => (
                <button
                  key={hitKey(hit)}
                  type="button"
                  className={s.hit}
                  aria-pressed={selected === hitKey(hit)}
                  onClick={() => onSelect(hit)}
                >
                  <strong>
                    <Marked text={hit.title || hit.path} ranges={hit.titleRangesUtf16} />
                  </strong>
                  <small>
                    {projectOf(hit, projectName) && `${projectOf(hit, projectName)} · `}
                    {hit.path}
                    {hit.line ? `:${hit.line}` : ""}
                  </small>
                  <span>
                    <Marked text={hit.snippet} ranges={hit.rangesUtf16} />
                  </span>
                </button>
              ))}
            </section>
          ),
      )}
    </div>
  );
}
