import { useId, useMemo } from "react";
import { messageFor } from "../../rpc/messages";
import { useRpcQuery } from "../../rpc/query";
import { titleProblem } from "./notePaths";
import s from "./notes.module.css";
import { treeRows } from "./treeRows";
import { useNoteTree } from "./useNoteTree";

export interface NewNote {
  title: string;
  folder: string;
  template: string | null;
}

/** Title, folder and template of a note to be made. With `noTemplate`, [없음] (`null`) comes first. */
export function NewNoteFields({
  value,
  onChange,
  noTemplate,
}: {
  value: NewNote;
  onChange(value: NewNote): void;
  noTemplate?: boolean;
}) {
  const id = useId();
  const tree = useNoteTree();
  const templates = useRpcQuery("notes.templates", {});
  const items = tree.data?.items;
  const folders = useMemo(
    () => treeRows(items ?? [], new Set()).flatMap((row) => (row.dir ? [row.path] : [])),
    [items],
  );
  const problem = titleProblem(value.title);
  const names = templates.data?.items.map((item) => item.name);
  const choice = (name: string | null) => (
    <label key={name ?? ""} className={s.choice}>
      <input
        type="radio"
        name={`${id}-template`}
        checked={value.template === name}
        onChange={() => onChange({ ...value, template: name })}
      />
      {name ?? "없음"}
    </label>
  );
  return (
    <>
      <div className={s.field}>
        <label htmlFor={`${id}-title`}>제목</label>
        <input
          id={`${id}-title`}
          value={value.title}
          onChange={(event) => onChange({ ...value, title: event.currentTarget.value })}
          aria-invalid={problem ? true : undefined}
          aria-describedby={problem ? `${id}-problem` : undefined}
          spellCheck={false}
        />
        {problem && (
          <span id={`${id}-problem`} className={s.problem}>
            {problem}
          </span>
        )}
      </div>
      <label className={s.field}>
        폴더
        <select value={value.folder} onChange={(event) => onChange({ ...value, folder: event.currentTarget.value })}>
          <option value="">보관함</option>
          {/* The chosen folder stays shown while the tree is read, or when the tree leaves it out. */}
          {value.folder && !folders.includes(value.folder) && <option value={value.folder}>{value.folder}</option>}
          {folders.map((folder) => (
            <option key={folder} value={folder}>
              {folder}
            </option>
          ))}
        </select>
      </label>
      <fieldset className={s.choices}>
        <legend>템플릿</legend>
        {noTemplate && choice(null)}
        {names?.map(choice)}
        {!noTemplate && names?.length === 0 && <p>등록된 템플릿이 없습니다.</p>}
        {templates.error && <p role="alert">{messageFor(templates.error.code, templates.error.detail).title}</p>}
      </fieldset>
    </>
  );
}
