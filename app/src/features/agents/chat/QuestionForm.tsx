import { type ReactNode, useId, useRef, useState } from "react";
import type { ChatField } from "../../../rpc/gen/rpc";
import { useKept } from "../../../workbench/kept";
import { type FieldValues, firstValues, missing } from "./answer";
import { CardButton } from "./CardButton";
import s from "./Chat.module.css";

/** What was picked or written, and what was typed beside the choices. */
interface Form {
  values: FieldValues;
  typed: Record<string, string>;
}
const blank: Form = { values: {}, typed: {} };

const choosing = (field: ChatField) => field.kind === "one" || field.kind === "many";
/** The options, and where others are taken, the preset values that are none of them. */
function choices(field: ChatField) {
  const more = field.other ? field.preset.filter((value) => !field.options.some((o) => o.value === value)) : [];
  return [...field.options, ...more.map((value) => ({ value, label: value, description: undefined }))];
}

/**
 * The fields of a question. No `<form>`: an Enter in a field, also the one that ends a Korean
 * composition, sends nothing.
 */
export function QuestionForm({
  keep,
  fields,
  disabled = false,
  invalid,
  buttonKey,
  onSend,
  children,
}: {
  /** Under this name the pane keeps what is written, except in secret fields. */
  keep: string;
  fields: ChatField[];
  disabled?: boolean;
  /** The field the daemon refused. */
  invalid?: string;
  buttonKey: string;
  onSend(values: FieldValues): void;
  /** The buttons beside [답 보내기]. */
  children?: ReactNode;
}): ReactNode {
  const id = useId();
  const [kept, setKept] = useKept<Form>(keep, blank);
  // A secret lives in memory only, as long as the field is drawn.
  const [secret, setSecret] = useState<Form>(blank);
  const first = firstValues(fields);
  const form = (field: ChatField) => (field.secret ? secret : kept);
  const picked = (field: ChatField) => form(field).values[field.name] ?? first[field.name]!;
  const typed = (field: ChatField) => form(field).typed[field.name] ?? "";
  const set = (field: ChatField, values: string[], other = typed(field)) =>
    (field.secret ? setSecret : setKept)((now) => ({
      values: { ...now.values, [field.name]: values },
      typed: { ...now.typed, [field.name]: other },
    }));
  // Only what is on screen: a preset that is no choice is not sent unseen.
  const shown = (field: ChatField) => {
    if (!choosing(field)) return picked(field);
    const listed = picked(field).filter((value) => choices(field).some((choice) => choice.value === value));
    return typed(field) ? [...listed, typed(field)] : listed;
  };
  const values = Object.fromEntries(fields.map((field) => [field.name, shown(field)]));
  const lacking = fields.find((field) => field.name === missing(fields, values));
  const said = useRef(lacking);
  if (lacking) said.current = lacking;

  return (
    <div className={s.question}>
      {fields.map((field, index) => {
        const label = field.label || field.name;
        const wrong = invalid === field.name || undefined;
        return (
          <div key={field.name}>
            {choosing(field) ? (
              <fieldset>
                <legend>{label}</legend>
                {choices(field).map((choice) => (
                  <label key={choice.value}>
                    <input
                      type={field.kind === "one" ? "radio" : "checkbox"}
                      name={`${id}${index}`}
                      aria-invalid={wrong}
                      checked={picked(field).includes(choice.value)}
                      onChange={(event) => {
                        const others = picked(field).filter((value) => value !== choice.value);
                        if (field.kind === "one") set(field, [choice.value], "");
                        else set(field, event.target.checked ? [...others, choice.value] : others);
                      }}
                    />
                    {choice.label}
                    {choice.description && <span className={s.note}>{choice.description}</span>}
                  </label>
                ))}
                {field.other && (
                  <label>
                    직접 입력
                    <input
                      type={field.secret ? "password" : "text"}
                      autoComplete="off"
                      aria-label={`${label} 직접 입력`}
                      aria-invalid={wrong}
                      value={typed(field)}
                      onChange={(event) => {
                        const text = event.target.value;
                        set(field, field.kind === "one" && text ? [] : picked(field), text);
                      }}
                    />
                  </label>
                )}
              </fieldset>
            ) : (
              <label>
                {label}
                <input
                  // A number input drops what it cannot read and changes under the wheel.
                  type={field.secret ? "password" : field.kind === "number" ? "text" : field.kind}
                  inputMode={field.kind === "number" ? "decimal" : undefined}
                  autoComplete="off"
                  aria-invalid={wrong}
                  value={picked(field)[0] ?? ""}
                  onChange={(event) => set(field, [event.target.value])}
                />
              </label>
            )}
            {wrong && <p className={s.note}>이 칸의 답이 맞지 않습니다.</p>}
          </div>
        );
      })}
      {/* Keeps its height once said, so that [답 보내기] does not move under the pointer. */}
      {said.current && (
        <p className={s.note} style={{ visibility: lacking ? undefined : "hidden" }}>
          {said.current.label || said.current.name} 칸을 채우세요.
        </p>
      )}
      <div className={s.answers}>
        <CardButton
          key={buttonKey}
          variant="primary"
          off={disabled || !!lacking}
          data-allow="send"
          onClick={() => onSend(values)}
        >
          답 보내기
        </CardButton>
        {children}
      </div>
    </div>
  );
}
