import { type ReactNode, useState } from "react";
import type { DatabaseChange, Field, View, ViewType } from "../../../rpc/gen/rpc";
import { Button, ConfirmDialog, Dialog, Select } from "../../../ui";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import s from "./database.module.css";
import { freshPress, type Settings, useDefinitionChange, validName } from "./definitionChange";
import { indexed, mergeFilters, mergeOrder, mergeSort, strip } from "./definitionMerge";
import { type DraftFilter, FilterRows, Preview, validFilters } from "./FilterRows";
import { freeId, proposeId } from "./ids";
import { useDialogDraft } from "./rowChanges";
import { type DraftSort, fieldOptions, Move, SortRows } from "./SortRows";

export const groupsFor = (fields: Field[]) => fields.filter((f) => f.type === "status" || f.type === "select");
type Submission = ReturnType<typeof useDefinitionChange>;
function Changes({ request }: { request: Submission }) {
  if (!request.changes.length) return null;
  return (
    <div role="status">
      <strong>다른 곳에서 바꾼 내용</strong>
      <ul>
        {request.changes.map((line) => (
          <li key={line}>{line}</li>
        ))}
      </ul>
      {request.overlap.length > 0 && (
        <p>양쪽에서 바꾼 항목: {request.overlap.join(", ")}. 이 창의 내용을 확인한 뒤 [적용]을 눌러 주세요.</p>
      )}
    </div>
  );
}
interface FormProps {
  title: string;
  request: Submission;
  change?: DatabaseChange;
  problem?: string;
  children?: ReactNode;
  beforeApply?: () => boolean;
}
export function SettingsDialog({ title, request, change, problem, children, beforeApply }: FormProps) {
  const { busy, locked, offline, close, submit, retry, text, watch } = request;
  const [opening] = useState(() => JSON.stringify(change));
  useDialogDraft(opening !== JSON.stringify(change));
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
          <Button onKeyDown={freshPress} aria-disabled={busy} onClick={close}>
            취소
          </Button>
          <Button
            onKeyDown={freshPress}
            variant="primary"
            aria-disabled={busy || undefined}
            disabled={!busy && (invalid || offline)}
            onClick={() => {
              if (!invalid && (retry || !beforeApply?.())) void submit(change);
            }}
          >
            {retry ?? "적용"}
          </Button>
        </>
      }
    >
      <Changes request={request} />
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
      focusCancel={request.refusals}
      onActionKeyDown={freshPress}
      confirmPending={busy}
      onCancel={close}
      onConfirm={() => {
        if (change && !problem) void submit(change);
      }}
    >
      <Changes request={request} />
      {problem && <div role="alert">{problem}</div>}
      {text && <div role="alert">{text}</div>}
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
  const [filters, filter] = useState<DraftFilter[]>(() => indexed(view?.filters ?? []));
  const [sort, order] = useState<DraftSort[]>(() => indexed(view?.sort ?? []));
  const [base, updateBase] = useState(props.definition);
  const [ambiguous, block] = useState(false);
  const existing = views.find((v) => v.id === view?.id && v.type === type);
  if (base !== request.definition) {
    const old = base === props.definition ? view : base.views.find((v) => v.id === view?.id);
    updateBase(request.definition);
    if (old && existing && !remove) {
      if (name === old.name) rename(existing.name);
      if (groupBy === old.groupBy) group(existing.groupBy);
      show(mergeOrder(old.columns, columns, existing.columns));
      const refreshed = mergeFilters(old.filters, filters, existing.filters);
      const sorted = mergeSort(old.sort, sort, existing.sort);
      block(refreshed.ambiguous || sorted.ambiguous);
      filter(refreshed.items);
      order(sorted.items);
    }
  }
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
    (ambiguous
      ? "현재 정의와 합칠 수 없는 조건이나 정렬이 있습니다. 적은 내용을 복사하고 다시 열어 주세요."
      : filters.length > 16 || sort.length > 4
        ? "필터는 16개, 정렬은 4개까지 둘 수 있습니다."
        : !validName(name)
          ? "이름을 1자부터 200자까지 적어 주세요."
          : type === "board" && !groups.some((f) => f.key === groupBy)
            ? "묶음을 골라 주세요."
            : columns.some((k) => !fields.some((f) => f.key === k))
              ? "없어진 속성은 표시할 수 없습니다."
              : undefined);
  const valid =
    validFilters(fields, filters) && sort.every((row) => row.key === "title" || fields.some((f) => f.key === row.key));
  let change: DatabaseChange | undefined;
  if (valid) {
    const result: View = {
      id,
      name,
      type,
      columns,
      filters: filters.map(strip),
      sort: sort.map(strip),
      ...(type === "board" ? { groupBy } : {}),
    };
    change = view
      ? {
          kind: "set_view",
          view: result,
          origins: { filters: filters.map((f) => f.origin ?? null), sort: sort.map((s) => s.origin ?? null) },
        }
      : { kind: "add_view", view: result };
  }
  const ordered = [...columns, ...fields.map((f) => f.key).filter((key) => !columns.includes(key))];
  return (
    <SettingsDialog title="보기 설정" request={request} change={change} problem={problem}>
      <label>
        이름 <input value={name} onChange={(e) => rename(e.target.value)} />
      </label>
      <Preview value={name} />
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
      <FilterRows original={props.definition.fields} fields={fields} filters={filters} onChange={filter} />
      <SortRows fields={fields} sort={sort} onChange={order} />
    </SettingsDialog>
  );
}
