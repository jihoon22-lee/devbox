import { type ComponentProps, type ReactNode, useId, useRef, useState } from "react";
import type { ChatField } from "../../../rpc/gen/rpc";
import { TextArea } from "../../../ui";
import { keysText } from "../detail/composeKey";
import { useComposeKeys } from "../detail/useComposeKeys";
import { type FieldValues, firstValues, missing, ownValue } from "./answer";
import c from "./Card.module.css";
import { CardButton } from "./CardButton";
import s from "./Chat.module.css";
import { useOpened } from "./opened";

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

/** Enter breaks the line here, also for who sends instructions with it: a card is not sent off by habit. */
function Lines({ id, onSend, ...props }: ComponentProps<typeof TextArea> & { id: string; onSend(): void }) {
  const { field } = useComposeKeys(id, onSend, () => false);
  return <TextArea {...props} {...field} id={id} aria-describedby={`${id}keys`} maxRows={8} />;
}

/**
 * The fields of a question. No `<form>`: an Enter in a field, also the one that ends a Korean
 * composition, sends nothing.
 */
export function QuestionForm({
  keep,
  fields,
  disabled = false,
  waits,
  invalid,
  buttonKey,
  onSend,
  children,
}: {
  /** Under this name what is written is kept while the row is off screen, except in secret fields. */
  keep: string;
  fields: ChatField[];
  disabled?: boolean;
  /** [답 보내기] was just drawn or moved. */
  waits?: boolean;
  /** The field the daemon refused. */
  invalid?: string;
  buttonKey: string;
  onSend(values: FieldValues): void;
  /** The buttons beside [답 보내기]. */
  children?: ReactNode;
}): ReactNode {
  const id = useId();
  const [kept, setKept] = useOpened<Form>(keep, blank);
  // A secret lives in memory only, as long as the field is drawn.
  const [secret, setSecret] = useState<Form>(blank);
  const first = firstValues(fields);
  const form = (field: ChatField) => (field.secret ? secret : kept);
  const picked = (field: ChatField) => ownValue(form(field).values, field.name) ?? first[field.name]!;
  const typed = (field: ChatField) => ownValue(form(field).typed, field.name) ?? "";
  const set = (field: ChatField, values: string[], other = typed(field)) => {
    const now = form(field);
    (field.secret ? setSecret : setKept)({
      values: { ...now.values, [field.name]: values },
      typed: { ...now.typed, [field.name]: other },
    });
  };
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
  const answers = useRef<HTMLDivElement>(null);
  // By a click, so that a key sends nothing that the button would not.
  const pressSend = () => answers.current?.querySelector<HTMLElement>('[data-allow="send"]')?.click();

  return (
    <div className={c.question}>
      {fields.map((field, index) => {
        const label = field.label || field.name;
        const wrong = invalid === field.name || undefined;
        const required = field.required && <span className={s.note}>필수</span>;
        const lines = field.multiline && !field.secret;
        const input = {
          "aria-required": field.required || undefined,
          "aria-invalid": wrong,
          value: picked(field)[0] ?? "",
          onChange: (event: { target: { value: string } }) => set(field, [event.target.value]),
        };
        return (
          <div key={field.name}>
            {choosing(field) ? (
              <fieldset>
                <legend>
                  {label} {required}
                </legend>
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
                {/* The field says it itself. */}
                {required && <span aria-hidden>{required}</span>}
                {lines ? (
                  <Lines {...input} id={`${id}${index}`} onSend={pressSend} />
                ) : (
                  <input
                    {...input}
                    // A number input drops what it cannot read and changes under the wheel.
                    type={field.secret ? "password" : field.kind === "number" ? "text" : field.kind}
                    inputMode={field.kind === "number" ? "decimal" : undefined}
                    autoComplete="off"
                  />
                )}
              </label>
            )}
            {lines && (
              <p id={`${id}${index}keys`} className={s.note}>
                {keysText(false, "답 보내기")}
              </p>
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
      <div ref={answers} className={c.answers}>
        <CardButton
          key={buttonKey}
          off={disabled || !!lacking}
          waits={waits}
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
