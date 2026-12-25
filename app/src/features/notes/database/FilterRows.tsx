import type { CellValue, Field, Filter, Op } from "../../../rpc/gen/rpc";
import { Button, Select } from "../../../ui";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { readInput } from "./cellInput";
import s from "./database.module.css";
import { opsFor } from "./definitionChange";
import { fieldOptions, title } from "./SortRows";

export type DraftFilter = Omit<Filter, "op"> & { op: Op | ""; origin?: number };
const needsValue = (op: DraftFilter["op"]) => op !== "" && op !== "empty" && op !== "filled";
function problem(field: Field | undefined, { op, value }: DraftFilter) {
  if (!field) return "이 속성이 없어졌습니다.";
  if (!op || !opsFor[field.type].some((item) => item.op === op)) return "조건을 골라 주세요.";
  if (!needsValue(op)) return;
  const values = op === "between" && Array.isArray(value) ? value : [value];
  for (const v of values) {
    if (!v?.length) return "값을 적어 주세요.";
    const result = readInput(field, v);
    if ("problem" in result) return result.problem;
  }
}
const target = (fields: Field[], key: string) => (key === "title" ? title : fields.find((f) => f.key === key));
export function validFilters(fields: Field[], filters: DraftFilter[]): filters is (Filter & { origin?: number })[] {
  return filters.every((row) => !problem(target(fields, row.key), row));
}

function FilterValue({
  field,
  original,
  row,
  label,
  change,
}: {
  field: Field;
  original?: Field;
  row: DraftFilter;
  label: string;
  change(value: CellValue): void;
}) {
  const { op, value } = row;
  const list = Array.isArray(value) ? value : [];
  const single = typeof value === "string" ? value : "";
  const stale = (v: string) => !field.options?.some((o) => o.value === v);
  const missing = (v: string) =>
    visible(original?.options?.find((o) => o.value === v)?.name ?? v) + " (" + visible(v) + ") · 없어진 선택지";
  if (field.type === "multi")
    return (
      <div className={s.setting}>
        {list.filter(stale).map((v) => (
          <label key={v}>
            <input type="checkbox" checked onChange={() => change(list.filter((x) => x !== v))} />
            {missing(v)}
          </label>
        ))}
        {field.options?.map(({ name, value }) => (
          <label key={value}>
            <input
              type="checkbox"
              checked={list.includes(value)}
              onChange={(e) => change(e.target.checked ? [...list, value] : list.filter((x) => x !== value))}
            />
            {visible(name)}
          </label>
        ))}
      </div>
    );
  if (field.options)
    return (
      <>
        {single && stale(single) && (
          <>
            <span>{missing(single)}</span>
            <Button size="sm" onClick={() => change("")}>
              선택 해제
            </Button>
          </>
        )}
        <Select
          label={label + " 값"}
          value={single}
          options={field.options.map((o) => ({ value: o.value, label: visible(o.name) }))}
          onChange={change}
        />
      </>
    );
  if (field.type === "text" || field.type === "url")
    return (
      <>
        <textarea rows={1} aria-label={label + " 값"} value={single} onChange={(e) => change(e.target.value)} />
        <Preview value={single} />
      </>
    );
  const date = field.type === "date";
  const input = (part: string, v: string, set: (v: string) => void) => (
    <input
      aria-label={label + " " + part}
      type={date ? "date" : "text"}
      inputMode={date ? undefined : "decimal"}
      value={v}
      onChange={(e) => set(e.target.value)}
    />
  );
  return op === "between" ? (
    <>
      {input("시작", list[0] ?? "", (v) => change([v, list[1] ?? ""]))}
      {input("끝", list[1] ?? "", (v) => change([list[0] ?? "", v]))}
    </>
  ) : (
    input("값", single, change)
  );
}

export function Preview({ value }: { value: string }) {
  const safe = visible(value);
  return safe === value ? null : <small dir="ltr">{safe}</small>;
}

export function FilterRows({
  fields,
  original,
  filters,
  onChange,
}: {
  fields: Field[];
  original: Field[];
  filters: DraftFilter[];
  onChange(filters: DraftFilter[]): void;
}) {
  const choices = fieldOptions([title, ...fields]);
  return (
    <fieldset>
      <legend>필터</legend>
      {filters.map((row, i) => {
        const label = "필터 " + (i + 1);
        const field = target(fields, row.key);
        const previous = target(original, row.key);
        const update = (value: DraftFilter) =>
          onChange(filters.map((old, n) => (n === i ? { ...value, origin: row.origin } : old)));
        const why = problem(field, row);
        const check = field?.type === "checkbox";
        const ops = field ? opsFor[field.type] : [];
        const conditions = ops.map(({ op, name }, n) => ({
          value: check && op === "is" ? String(n === 0) : op,
          label: name,
        }));
        const condition = check && row.op === "is" ? String(row.value) : row.op;
        return (
          <div className={s.setting} key={label}>
            {!field && (
              <div>
                <strong>{visible(previous?.name ?? row.key)}</strong> · {visible(row.key)} ·{" "}
                {opsFor[previous?.type ?? "text"].find((o) => o.op === row.op)?.name}
                {row.value !== undefined && (
                  <>
                    <textarea
                      aria-label={label + " 이전 값"}
                      readOnly
                      value={Array.isArray(row.value) ? row.value.join(", ") : row.value}
                    />
                    <Preview value={Array.isArray(row.value) ? row.value.join(", ") : row.value} />
                  </>
                )}
              </div>
            )}
            <Select
              label={label + " 속성"}
              value={row.key}
              options={choices}
              onChange={(key) => update({ key, op: "" })}
            />
            <Select
              label={label + " 조건"}
              value={condition}
              options={conditions}
              placeholder="조건"
              onChange={(value) => {
                if (value === "true" || value === "false") update({ key: row.key, op: "is", value });
                else update({ key: row.key, op: value as Op });
              }}
            />
            {field && needsValue(row.op) && !check && (
              <FilterValue
                original={previous}
                field={field}
                row={row}
                label={label}
                change={(value) => update({ ...row, value })}
              />
            )}
            <Button size="sm" onClick={() => onChange(filters.filter((_, n) => n !== i))}>
              필터 삭제
            </Button>
            {why && <span role="alert">{why}</span>}
          </div>
        );
      })}
      <Button
        size="sm"
        disabled={filters.length >= 16}
        onClick={() => onChange([...filters, { key: "title", op: "" }])}
      >
        필터 추가
      </Button>
    </fieldset>
  );
}
