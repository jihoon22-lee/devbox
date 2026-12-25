import { createContext, type ReactNode, useContext, useId, useLayoutEffect, useRef } from "react";
import type { ChatAnswer, ChatChoice, ChatField, ChatItemBody, TimelineItem, ToolOption } from "../../../rpc/gen/rpc";
import frame from "./Answers.module.css";
import { toAnswer } from "./answer";
import c from "./Card.module.css";
import { AskedContext, CardButton } from "./CardButton";
import s from "./Chat.module.css";
import { allowed, refuses } from "./cardRules";
import { ANSWERING, choiceLabel, INCOMPLETE, OWN_WORDS, stateLine } from "./chatText";
import { QuestionForm } from "./QuestionForm";
import { useStillness } from "./useStillness";

export type Request = Extract<ChatItemBody, { kind: "request" }>;

/** What an open card answers with. It outlives what is drawn in the card. */
export interface CardAnswering {
  /** An answer is on its way. */
  locked: boolean;
  /** Nothing can be sent now. */
  off: boolean;
  /** A stop is on its way: the daemon allows nothing. */
  stopping: boolean;
  /** The field the daemon refused. */
  invalid?: string;
  /** `asked`: what the pressed button stood under. */
  answer(asked: { request: string; shown: string }, answer: ChatAnswer): void;
}
/** Without it a card is only read. */
export const CardContext = createContext<CardAnswering | undefined>(undefined);

interface Props {
  item: TimelineItem;
  body: Request;
  /** What is still to be done before anything can be allowed. */
  hold?: string;
  /** Whether all that is asked was in view. Asked by a press that allows: `hold` may be a frame late. */
  seen?(): boolean;
}

/** What became of a request, and while it is open the buttons that answer it. Keyed by what the card shows. */
export function Answers(props: Props): ReactNode {
  const card = useContext(CardContext);
  const { body, item } = props;
  const open = card && body.state.type === "open";
  if (open && item.shown) return <Buttons {...props} shown={item.shown} card={card} />;
  return (
    <>
      <Fields body={body} />
      <p className={s.note}>{stateLine(body)}</p>
      {/* Every answer has to name what was shown, a refusal too. The daemon always says it. */}
      {open && <p className={s.note}>이 요청에는 여기서 답할 수 없습니다.</p>}
    </>
  );
}

const fieldsOf = ({ ask }: Request): ChatField[] => (ask.type === "question" ? ask.fields : []);

/** The names of the fields, where no form can be filled in. */
function Fields({ body }: { body: Request }) {
  const fields = fieldsOf(body);
  if (!fields.length) return null;
  return (
    <ul className={s.files}>
      {fields.map((field, index) => (
        <li key={index}>{field.label || field.name}</li>
      ))}
    </ul>
  );
}

function Buttons({ item, body, hold, seen, shown, card }: Props & { shown: string; card: CardAnswering }) {
  const { locked, off, stopping } = card;
  const { id, answers } = body;
  const yes = allowed(body, shown);
  const uid = useId();
  const box = useRef<HTMLDivElement>(null);
  const asked = useContext(AskedContext);
  const { still, waits } = useStillness(box);
  // biome-ignore lint/correctness/useExhaustiveDependencies: Counted again when a yes comes back.
  useLayoutEffect(() => still.again(), [still, locked, hold]);

  useLayoutEffect(() => {
    const el = box.current!;
    // Runs while the box is still in the document. A focus of its buttons is their own to pass on.
    return () => {
      if (document.activeElement === el) el.closest<HTMLElement>("[data-row]")?.focus();
    };
  }, []);

  /** `key`: which button it is, for the time it has stood still. */
  const press = (key: string, answer: ChatAnswer, allows: boolean) => {
    if (off) return;
    if (allows) {
      if (!yes || hold || stopping || seen?.() === false) return;
      if (!still.stood(key)) return;
    }
    card.answer({ request: id, shown }, answer);
  };
  const button = (key: string, label: string, allows: boolean, answer: ChatAnswer) => (
    <CardButton
      key={key}
      off={off || (allows && (stopping || !!hold))}
      waits={allows && waits}
      data-allow={allows ? key : undefined}
      onClick={() => press(key, answer, allows)}
    >
      {label}
    </CardButton>
  );
  const choose = (choice: ChatChoice) =>
    button(choice, choiceLabel(choice), !refuses(choice), { type: "choice", choice });
  /** In the tool's own words. Whatever it does not call a refusal is held back like a yes. */
  const pick = ({ value, label, refuses: no }: ToolOption) =>
    button(`option:${value}`, label, !no, { type: "fields", fields: [{ name: "option", values: [value] }] });
  const fields = fieldsOf(body);
  const own = yes ? (body.options ?? []) : [];
  const offered = yes ? answers : answers.filter(refuses);
  return (
    // Where [요청 보기] leads to: no button gets the focus by itself.
    <div ref={box} role="group" aria-labelledby={asked && `${asked}title`} tabIndex={-1} data-answers>
      {!yes && <Fields body={body} />}
      <p className={s.note}>{locked ? ANSWERING : stateLine(body)}</p>
      {!yes && <p className={s.note}>{INCOMPLETE}</p>}
      {yes && fields.length > 0 ? (
        <QuestionForm
          keep={`${item.position}:${shown}`}
          fields={fields}
          disabled={off || stopping}
          waits={waits}
          invalid={card.invalid}
          buttonKey={`${id}:send`}
          onSend={(values) => press("send", toAnswer(fields, values), true)}
        >
          {offered.map(choose)}
        </QuestionForm>
      ) : (
        <>
          {/* Apart from ours: a tool may call an option that allows [거절]. */}
          {own.length > 0 && (
            <div role="group" aria-labelledby={uid} className={frame.own}>
              <p id={uid} className={s.note}>
                {OWN_WORDS}
              </p>
              <div className={c.answers}>{own.map(pick)}</div>
            </div>
          )}
          <div className={c.answers}>
            {offered.map(choose)}
            {hold && yes && <span className={s.note}>{hold}</span>}
          </div>
        </>
      )}
    </div>
  );
}
