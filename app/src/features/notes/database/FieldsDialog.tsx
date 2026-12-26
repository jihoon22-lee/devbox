import { useState } from "react";
import type { Field, View } from "../../../rpc/gen/rpc";
import { Button, Dialog } from "../../../ui";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import s from "./database.module.css";
import { type Settings, useDefinitionChange } from "./definitionChange";
import { FieldForm, fieldNames } from "./FieldForm";
import { RemoveDialog } from "./ViewDialog";

function grouping(views: View[], key: string) {
  const boards = views.filter((v) => v.type === "board" && v.groupBy === key);
  if (boards.length)
    return "이 속성으로 묶은 보드가 있어 지울 수 없습니다: " + boards.map((v) => visible(v.name)).join(", ");
}

function RemoveField(props: Settings & { field: Field }) {
  const request = useDefinitionChange(props);
  const { views, fields } = request.definition;
  const { key } = props.field;
  const field = fields.find((f) => f.key === key && f.type === props.field.type);
  const affected = views.filter((view) => [...view.filters, ...view.sort].some((item) => item.key === key));
  const body =
    "‘" +
    visible(field?.name ?? props.field.name) +
    "’ 속성을 정의에서 지웁니다. 노트에 적힌 값은 남고, 같은 키로 다시 추가하면 보입니다." +
    (affected.length
      ? " 이 속성을 쓰는 필터와 정렬도 빠집니다: " + affected.map((v) => visible(v.name)).join(", ") + "."
      : "");
  return (
    <RemoveDialog
      title="속성 삭제"
      request={request}
      body={body}
      change={{ kind: "remove_field", key }}
      problem={field ? grouping(views, key) : "이 속성이 없어졌습니다."}
    />
  );
}

type Edit = { mode: "add" } | { mode: "rename" | "options" | "remove"; field: Field };
export function FieldsDialog(props: Settings & { active: string | null }) {
  const [form, edit] = useState<Edit>();
  const { fields, views } = props.definition;
  if (form?.mode === "remove") return <RemoveField {...props} field={form.field} />;
  if (form)
    return (
      <FieldForm {...props} field={form.mode === "add" ? undefined : form.field} options={form.mode === "options"} />
    );
  return (
    <Dialog
      open
      title="속성"
      width={680}
      onOpenChange={(open) => {
        if (!open) props.onClose();
      }}
      footer={<Button onClick={() => props.onClose()}>닫기</Button>}
    >
      <div className={s.settings}>
        {fields.map((field) => {
          const name = visible(field.name);
          const why = grouping(views, field.key);
          return (
            <fieldset key={field.key}>
              <legend>{name}</legend>
              <div className={s.setting}>
                <span>{fieldNames[field.type]}</span>
                <code>{visible(field.key)}</code>
                <Button size="sm" onClick={() => edit({ mode: "rename", field })}>
                  이름 바꾸기
                </Button>
                {field.options && (
                  <Button size="sm" onClick={() => edit({ mode: "options", field })}>
                    선택지
                  </Button>
                )}
                <Button size="sm" disabled={!!why} onClick={() => edit({ mode: "remove", field })}>
                  속성 삭제
                </Button>
              </div>
              {why && <div>{why}</div>}
            </fieldset>
          );
        })}
        <Button disabled={fields.length >= 64} onClick={() => edit({ mode: "add" })}>
          속성 추가
        </Button>
      </div>
    </Dialog>
  );
}
