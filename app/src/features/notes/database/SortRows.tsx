import type { Field, Sort } from "../../../rpc/gen/rpc";
import { Button, Select } from "../../../ui";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import s from "./database.module.css";

export const title: Field = { key: "title", type: "text", name: "제목" };
export function fieldOptions(fields: Field[]) {
  return fields.map((f) => ({ value: f.key, label: visible(f.name) }));
}

export function Move<T>({ items, index, onChange }: { items: T[]; index: number; onChange(items: T[]): void }) {
  function move(offset: number) {
    const next = items.slice();
    next.splice(index + offset, 0, ...next.splice(index, 1));
    onChange(next);
  }
  return (
    <>
      <Button size="sm" disabled={!index} onClick={() => move(-1)}>
        위로
      </Button>
      <Button size="sm" disabled={index === items.length - 1} onClick={() => move(1)}>
        아래로
      </Button>
    </>
  );
}

export type DraftSort = Sort & { origin?: number };
export function SortRows({
  fields,
  sort,
  onChange,
}: {
  fields: Field[];
  sort: DraftSort[];
  onChange(sort: DraftSort[]): void;
}) {
  const choices = fieldOptions([title, ...fields]);
  return (
    <fieldset>
      <legend>정렬</legend>
      {sort.map((row, i) => {
        const label = "정렬 " + (i + 1);
        const update = (value: DraftSort) => onChange(sort.map((old, n) => (n === i ? value : old)));
        return (
          <div className={s.setting} key={label}>
            <Select
              label={label + " 속성"}
              value={row.key}
              options={choices}
              onChange={(key) => update({ ...row, key })}
            />
            <Select
              label={label + " 차례"}
              value={row.dir}
              options={[
                { value: "asc", label: "오름차순" },
                { value: "desc", label: "내림차순" },
              ]}
              onChange={(dir) => update({ ...row, dir: dir === "asc" ? "asc" : "desc" })}
            />
            <Move items={sort} index={i} onChange={onChange} />
            <Button size="sm" onClick={() => onChange(sort.filter((_, n) => n !== i))}>
              정렬 삭제
            </Button>
            {!choices.some((item) => item.value === row.key) && <span role="alert">이 속성이 없어졌습니다.</span>}
          </div>
        );
      })}
      <Button size="sm" disabled={sort.length >= 4} onClick={() => onChange([...sort, { key: "title", dir: "asc" }])}>
        정렬 추가
      </Button>
    </fieldset>
  );
}
