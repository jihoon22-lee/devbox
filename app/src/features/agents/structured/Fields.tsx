import { useId } from "react";
import s from "./Surface.module.css";
import type { Edit, FieldBlock, FieldValue } from "./selection";

export function Field({
  block,
  edit,
  change,
  canDraft,
}: {
  block: FieldBlock;
  edit?: Edit;
  change: (next: Edit) => void;
  canDraft: boolean;
}) {
  const name = useId();
  const current = edit?.value ?? block.value;
  const update = (value: FieldValue) => change({ value, include: true });
  const options = Array.isArray(current) ? current : [];
  const input = {
    disabled: !canDraft,
    maxLength: 8192,
    value: String(current),
    onChange: (e: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) => update(e.currentTarget.value),
  };
  return (
    <div className={s.field}>
      {block.kind === "choice" ? (
        <fieldset className={s.options} disabled={!canDraft}>
          <legend>{block.label}</legend>
          {block.options.map((op) => (
            <label className={s.check} key={op.value}>
              <input
                name={name}
                type={block.multiple ? "checkbox" : "radio"}
                checked={options.includes(op.value)}
                onChange={(e) =>
                  update(
                    !block.multiple
                      ? [op.value]
                      : e.currentTarget.checked
                        ? [...options, op.value]
                        : options.filter((v) => v !== op.value),
                  )
                }
              />
              {op.label}
            </label>
          ))}
        </fieldset>
      ) : block.kind === "checkbox" ? (
        <label className={s.check}>
          <input
            type="checkbox"
            disabled={!canDraft}
            checked={current === true}
            onChange={(e) => update(e.currentTarget.checked)}
          />
          {block.label}
        </label>
      ) : (
        <label>
          {block.label}
          {block.multiline ? <textarea {...input} rows={3} /> : <input type="text" {...input} />}
        </label>
      )}
      {canDraft && (
        <label className={s.include}>
          <input
            type="checkbox"
            aria-label={block.label + " 초안에 포함"}
            checked={!!edit?.include}
            onChange={(e) => change({ value: current, include: e.currentTarget.checked })}
          />
          초안에 포함
        </label>
      )}
    </div>
  );
}
