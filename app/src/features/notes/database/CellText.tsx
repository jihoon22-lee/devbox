import type { Cell, Field } from "../../../rpc/gen/rpc";
import { openExternal } from "../../../shell/external";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import s from "./database.module.css";
import { cellReason, shortTitle } from "./texts";

export function Issue({ reason }: { reason: string }) {
  return (
    <span className={s.issue} title={shortTitle(reason)}>
      <span>확인 필요</span>
      <span className={s.hidden}>{reason}</span>
    </span>
  );
}

export function webAddress(field: Field, cell?: Cell) {
  const value = cell?.value;
  return !cell?.issue &&
    field.type === "url" &&
    typeof value === "string" &&
    /^https?:\/\//i.test(value) &&
    URL.canParse(value)
    ? value
    : undefined;
}
export function CellText({ field, cell }: { field: Field; cell?: Cell }) {
  const value = cell?.value;
  if (cell?.issue) {
    const raw = cell.issue.kind === "unread" ? cell.issue.raw : value;
    const text = visible(Array.isArray(raw) ? raw.join(", ") : (raw ?? ""));
    return (
      <>
        <Issue reason={cellReason(cell.issue, field.type)} />
        <span className={s.cut} title={shortTitle(text)}>
          {text}
        </span>
      </>
    );
  }
  if (field.type === "checkbox") {
    const checked = value === "true";
    return (
      <span
        role="checkbox"
        aria-readonly="true"
        aria-checked={value == null ? "mixed" : checked}
        aria-label={visible(field.name)}
        className={s.check}
      >
        {value == null ? "−" : checked ? "✓" : ""}
      </span>
    );
  }
  if (value == null) return null;
  const name = (item: string) => field.options?.find((o) => o.value === item)?.name ?? item;
  const text = visible((Array.isArray(value) ? value.map(name).join(", ") : name(value)).replace(/\r?\n/g, " "));
  const web = webAddress(field, cell);
  return (
    <>
      <span className={s.cut} title={shortTitle(text)}>
        {text}
      </span>
      {web && (
        <button
          type="button"
          data-open-web=""
          title="열기 (Ctrl+Enter)"
          tabIndex={-1}
          onClick={() => void openExternal(web)}
        >
          열기
        </button>
      )}
    </>
  );
}
