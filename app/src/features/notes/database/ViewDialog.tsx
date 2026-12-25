import { type ReactNode, useState } from "react";
import type { DatabaseChange, Field, View, ViewType } from "../../../rpc/gen/rpc";
import { Button, ConfirmDialog, Dialog, Select } from "../../../ui";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import s from "./database.module.css";
import { type Settings, useDefinitionChange, validName } from "./definitionChange";
import { type DraftFilter, displayInput, FilterRows, validFilters } from "./FilterRows";
import { freeId, proposeId } from "./ids";
import { fieldOptions, Move, SortRows } from "./SortRows";

export const groupsFor = (fields: Field[]) => fields.filter((f) => f.type === "status" || f.type === "select");
type Submission = ReturnType<typeof useDefinitionChange>;
interface FormProps {
  title: string;
  request: Submission;
  change?: DatabaseChange;
  problem?: string;
  children?: ReactNode;
}
export function SettingsDialog({ title, request, change, problem, children }: FormProps) {
  const { busy, locked, offline, close, submit, retry, text, watch } = request;
  const invalid = !retry && (!change || !!problem);
  return (
    <Dialog
      open
      title={title}
      width={680}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      footer={
        <>
          <Button aria-disabled={busy} onClick={close}>
            취소
          </Button>
          <Button
            variant="primary"
            aria-disabled={busy || undefined}
            disabled={!busy && (invalid || offline)}
            onClick={() => {
              if (!invalid) void submit(change);
            }}
          >
            {retry ?? "적용"}
          </Button>
        </>
      }
    >
      <div ref={watch} className={s.settings} inert={locked}>
        {children}
      </div>
      {problem && <div role="alert">{problem}</div>}
      {text && <div role="alert">{text}</div>}
      {offline && <div role="status">데몬에 연결되면 바꿀 수 있습니다.</div>}
    </Dialog>
  );
}

export function RemoveDialog({ title, request, change, problem, body }: FormProps & { body: string }) {
  const { busy, offline, close, submit, retry, text } = request;
  return (
    <ConfirmDialog
      open
      title={title}
      body={body}
      confirmLabel={retry ?? (text ? "적용" : "삭제")}
      disabled={offline || !!problem || !change}
      cancelDisabled={busy}
      confirmPending={busy}
      onCancel={close}
      onConfirm={() => {
        if (change && !problem) void submit(change);
      }}
    >
      {(problem || text) && <div role="alert">{problem || text}</div>}
    </ConfirmDialog>
  );
}

export function ViewDialog(props: Settings & { type: ViewType; view?: View; remove?: boolean }) {
  const { type, view, remove } = props;
  const request = useDefinitionChange(props);
  const { views, fields } = request.definition;
  const groups = groupsFor(fields);
  const [name, rename] = useState(view?.name ?? (type === "board" ? "보드" : "표"));
  const [groupBy, group] = useState(view?.groupBy ?? groups.find((f) => f.type === "status")?.key ?? groups[0]?.key);
  const [columns, show] = useState(() => view?.columns ?? fields.map((f) => f.key));
  const [filters, filter] = useState<DraftFilter[]>(view?.filters ?? []);
  const [sort, order] = useState(view?.sort ?? []);
  const existing = views.find((v) => v.id === view?.id && v.type === type);
  const gone = view && !existing ? "이 보기가 없어졌습니다." : undefined;
  if (remove && view)
    return (
      <RemoveDialog
        title="보기 삭제"
        body={"‘" + visible(existing?.name ?? view.name) + "’ 보기를 지웁니다. 행과 다른 보기는 그대로입니다."}
        request={request}
        change={{ kind: "remove_view", id: view.id }}
        problem={gone}
      />
    );

  const id = view?.id ?? freeId(proposeId(name, false), "view", new Set(views.map((v) => v.id)));
  const problem =
    gone ??
    (!validName(name)
      ? "이름을 1자부터 200자까지 적어 주세요."
      : type === "board" && !groups.some((f) => f.key === groupBy)
        ? "묶음을 골라 주세요."
        : columns.some((k) => !fields.some((f) => f.key === k))
          ? "없어진 속성은 표시할 수 없습니다."
          : undefined);
  const valid =
    validFilters(fields, filters) && sort.every((row) => row.key === "title" || fields.some((f) => f.key === row.key));
  const change: DatabaseChange | undefined = valid
    ? {
        kind: view ? "set_view" : "add_view",
        view: { id, name, type, columns, filters, sort, ...(type === "board" ? { groupBy } : {}) },
      }
    : undefined;
  const ordered = [...columns, ...fields.map((f) => f.key).filter((key) => !columns.includes(key))];
  return (
    <SettingsDialog title="보기 설정" request={request} change={change} problem={problem}>
      <label>
        이름 <input value={displayInput(name)} onChange={(e) => rename(e.target.value)} />
      </label>
      {type === "board" && (
        <div className={s.setting}>
          묶음
          <Select label="묶음" value={groupBy ?? ""} options={fieldOptions(groups)} onChange={group} />
        </div>
      )}
      <fieldset>
        <legend>표시할 속성</legend>
        {ordered.map((key, index) => {
          const field = fields.find((f) => f.key === key);
          const checked = columns.includes(key);
          return (
            <div key={key} className={s.setting}>
              <label>
                <input
                  type="checkbox"
                  checked={checked}
                  onChange={() => show(checked ? columns.filter((k) => k !== key) : [...columns, key])}
                />
                {visible(field?.name ?? key)}
              </label>
              {checked && <Move items={columns} index={index} onChange={show} />}
            </div>
          );
        })}
      </fieldset>
      <FilterRows fields={fields} filters={filters} onChange={filter} />
      <SortRows fields={fields} sort={sort} onChange={order} />
    </SettingsDialog>
  );
}
