import { useRef, useState } from "react";
import type { Choice, DatabaseChange, Field, FieldType } from "../../../rpc/gen/rpc";
import { Button, ConfirmDialog, Select } from "../../../ui";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import s from "./database.module.css";
import { type Settings, useDefinitionChange, validName } from "./definitionChange";
import { displayInput } from "./FilterRows";
import { freeId, proposeId, validKey } from "./ids";
import { Move } from "./SortRows";
import { SettingsDialog } from "./ViewDialog";

export const fieldNames: Record<FieldType, string> = {
  text: "글",
  url: "주소",
  number: "숫자",
  date: "날짜",
  checkbox: "체크",
  select: "선택",
  status: "상태",
  multi: "다중 선택",
};
type Draft = { id: number; name: string; value?: string };

function choices(list: Draft[], original: Choice[]): Choice[] {
  // A deleted value may still be present in row notes. Do not reuse it within the edit.
  const taken = new Set(original.map((c) => c.value));
  return list.map((item) => {
    const value = item.value ?? freeId(proposeId(item.name, true), "option", taken);
    taken.add(value);
    return { name: item.name, value };
  });
}

function Options({ list, onChange }: { list: Draft[]; onChange(list: Draft[]): void }) {
  const [removing, ask] = useState<Draft>();
  const next = useRef(list.length);
  return (
    <fieldset>
      <legend>선택지</legend>
      {list.map((item, i) => (
        <div className={s.setting} key={item.id}>
          <input
            aria-label={"선택지 " + (i + 1) + " 이름"}
            value={displayInput(item.name)}
            onChange={(e) => onChange(list.map((old) => (old === item ? { ...old, name: e.target.value } : old)))}
          />
          {item.value && <code>{visible(item.value)}</code>}
          <Move items={list} index={i} onChange={onChange} />
          <Button size="sm" onClick={() => ask(item)}>
            선택지 삭제
          </Button>
        </div>
      ))}
      <Button
        size="sm"
        disabled={list.length >= 200}
        onClick={() => onChange([...list, { id: next.current++, name: "" }])}
      >
        선택지 추가
      </Button>
      {removing && (
        <ConfirmDialog
          open
          title="선택지 삭제"
          body="이 선택지를 쓰는 행의 값은 그대로 남고 확인 필요로 보입니다."
          confirmLabel="삭제"
          onCancel={() => ask(undefined)}
          onConfirm={() => {
            onChange(list.filter((item) => item !== removing));
            ask(undefined);
          }}
        >
          {visible(removing.name)}
        </ConfirmDialog>
      )}
    </fieldset>
  );
}

export function FieldForm(props: Settings & { active: string | null; field?: Field; options: boolean }) {
  const { active, field, options } = props;
  const request = useDefinitionChange(props);
  const { fields, views } = request.definition;
  const [type, choose] = useState<FieldType>(field?.type ?? "text");
  const [name, rename] = useState(field?.name ?? "");
  const [custom, setKey] = useState<string>();
  const [list, edit] = useState<Draft[]>(() => field?.options?.map((c, id) => ({ ...c, id })) ?? []);
  const taken = new Set(props.definition.fields.map((f) => f.key));
  const key = field?.key ?? custom ?? (name ? freeId(proposeId(name, true), "field", taken) : "");
  const withOptions = options || (!field && ["select", "status", "multi"].includes(type));
  const current = fields.find((f) => f.key === key);
  const available = current?.options ?? [];
  const original = field?.options ?? [];
  const added = available.filter((c) => !original.some((o) => o.value === c.value));
  const result = [...choices(list, [...original, ...added]), ...added];
  function problem() {
    if (field && (!current || current.type !== type)) return "이 속성이 없어졌습니다.";
    if (!field && active !== null && !views.some((v) => v.id === active)) return "이 보기가 없어졌습니다.";
    if (!options && !validName(name)) return "이름을 1자부터 200자까지 적어 주세요.";
    if (!field && !validKey(key)) return "속성 키로 쓸 수 없습니다.";
    if (!field && current) return "이미 쓰는 키입니다.";
    if (withOptions && result.some((o) => !validName(o.name))) return "선택지 이름을 1자부터 200자까지 적어 주세요.";
    if (withOptions && result.length > 200) return "선택지는 200개까지 둘 수 있습니다.";
  }
  const change: DatabaseChange = !field
    ? { kind: "add_field", view: active, field: { key, name, type, ...(withOptions ? { options: result } : {}) } }
    : options
      ? { kind: "set_options", key, options: result }
      : { kind: "rename_field", key, name };
  return (
    <SettingsDialog title="속성" request={request} change={change} problem={problem()}>
      {field && (
        <div className={s.setting}>
          <strong>{visible(field.name)}</strong>
          {fieldNames[type]}
          <code>{visible(key)}</code>
        </div>
      )}
      {!options && (
        <label>
          이름 <input value={displayInput(name)} onChange={(e) => rename(e.target.value)} />
        </label>
      )}
      {!field && (
        <>
          <div className={s.setting}>
            형
            <Select
              label="형"
              options={Object.entries(fieldNames).map(([value, label]) => ({ value, label }))}
              value={type}
              onChange={(v) => choose(v as FieldType)}
            />
          </div>
          <label>
            키 <input value={displayInput(key)} onChange={(e) => setKey(e.target.value)} />
          </label>
        </>
      )}
      {withOptions && <Options list={list} onChange={edit} />}
      {added.length > 0 && options && (
        <p>새로 생긴 선택지도 남습니다: {added.map((c) => visible(c.name)).join(", ")}</p>
      )}
    </SettingsDialog>
  );
}
