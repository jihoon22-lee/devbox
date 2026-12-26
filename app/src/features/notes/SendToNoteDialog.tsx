import { useEffect, useId, useRef, useState } from "react";
import type { ErrorCode } from "../../rpc/client";
import type { InsertPlace } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { mainWindow } from "../../shell/mainWindow";
import { Banner, Button, Dialog, TextArea, type ToastInput, useToasts } from "../../ui";
import { openTarget } from "../../workbench/open";
import { NewNoteFields } from "./NewNoteFields";
import { NoteEnd } from "./NoteEnd";
import { NotePicker } from "./NotePicker";
import { noteTarget } from "./notePaths";
import s from "./notes.module.css";
import {
  CHANGED,
  canSend,
  complete,
  NOWHERE,
  type Problem,
  placed,
  SECRET_TITLE,
  type SendState,
  VAULT_CHANGED,
} from "./sendState";
import { type Parcel, useSendToNote } from "./sendToNote";
import { useSending } from "./useSending";

/** The window "노트로 보내기", while there is a text for it. */
export function SendToNote() {
  const parcel = useSendToNote((state) => state.parcel);
  return parcel && <SendToNoteDialog parcel={parcel} onClose={() => useSendToNote.setState({ parcel: undefined })} />;
}

/** A window of its own has no panes a note could open in. */
const toOpen = (path: string): Partial<ToastInput> =>
  mainWindow() ? { action: { label: "노트 열기", run: () => openTarget(noteTarget(path)) } } : {};

const reasonOf = ({ code, detail, diagnosticId }: Problem) =>
  code === CHANGED
    ? "넣을 글이나 노트가 바뀌었습니다. 확인하고 다시 누르세요."
    : messageText(code as ErrorCode, detail, diagnosticId);

/** What the words beside the three buttons say already. */
const LOST: ReadonlySet<string> = new Set(["connection_lost", "notes.append_uncertain"]);

/** Where the text will go, in the words of the daemon's answer. */
function placeText(state: SendState): string {
  if (state.step === "looking") return "확인하는 중…";
  if (!state.seen || !placed(state)) return "";
  const { place, path } = state.seen;
  if (state.step === "unsure" && (place.kind === "new" || state.detached)) return "넣을 곳을 확인하지 못했습니다.";
  if (place.kind === "existing") return `‘${path}’의 맨 끝에 넣습니다.`;
  return `‘${path}’를 만들어 넣습니다.${place.template ? " 템플릿의 글 아래에 들어갑니다." : ""}`;
}

function SendToNoteDialog({ parcel, onClose }: { parcel: Parcel; onClose(): void }) {
  const push = useToasts.getState().push;
  const id = useId();
  const { state, named, asking, choose, write, look, send, again, rewrite } = useSending(parcel, (path, detached) => {
    onClose();
    push({ tone: "ok", title: `‘${path}’에 넣었습니다.`, ...(!detached && toOpen(path)) });
  });
  const { step, place, text, seen, problem } = state;
  const unsure = step === "unsure";
  const unconfirmed = place.kind === "new" || state.detached;
  const [edited, setEdited] = useState(false);
  const composing = useRef(false);
  const body = useRef<HTMLDivElement>(null);
  // The pressed button and the fields lose the focus while they are locked.
  const locked = useRef(false);
  useEffect(() => {
    if (locked.current && !asking && document.activeElement === document.body)
      body.current?.closest<HTMLElement>("[role=dialog]")?.focus();
    locked.current = asking;
  }, [asking]);
  /** The place of the other choice, for when the user goes back to it. */
  const other = useRef<InsertPlace>(NOWHERE);
  useEffect(() => {
    if (problem?.code === VAULT_CHANGED) other.current = { kind: "new", folder: "", template: null, title: "" };
  }, [problem]);
  const turn = () => {
    const next = other.current;
    other.current = place;
    choose(next);
  };
  const close = () => {
    if (asking) return;
    onClose();
    if (unsure && unconfirmed) push({ tone: "warn", title: "노트에 넣었는지 확인하지 못했습니다." });
    else if (unsure && seen)
      push({ tone: "warn", title: `‘${seen.path}’에 넣었는지 확인하지 못했습니다.`, ...toOpen(seen.path) });
  };
  return (
    <Dialog
      open
      width={640}
      title="노트로 보내기"
      // Escape and a press outside. They take neither a text the user wrote nor the end of a syllable.
      onOpenChange={() => {
        if (!edited && !composing.current) close();
      }}
      footer={
        <>
          <Button disabled={asking} onClick={close}>
            닫기
          </Button>
          <Button variant="primary" disabled={asking || !canSend(state)} onClick={send}>
            넣기
          </Button>
        </>
      }
    >
      <div
        ref={body}
        className={s.newNote}
        onCompositionStart={() => {
          composing.current = true;
        }}
        onCompositionEnd={() => {
          composing.current = false;
        }}
      >
        <fieldset className={s.lock} disabled={asking || unsure}>
          <fieldset className={s.choices}>
            <legend>넣을 곳</legend>
            {(["new", "existing"] as const).map((kind) => (
              <label key={kind} className={s.choice}>
                <input type="radio" name={`${id}-place`} checked={place.kind === kind} onChange={turn} />
                {kind === "new" ? "새 노트" : "있는 노트"}
              </label>
            ))}
          </fieldset>
          {place.kind === "existing" ? (
            <NotePicker value={place.path} onChoose={(path) => choose({ kind: "existing", path })} />
          ) : (
            named && <NewNoteFields value={place} onChange={(value) => choose({ kind: "new", ...value })} noTemplate />
          )}
          <p role="status" className={s.problem}>
            {placeText(state)}
          </p>
          <label className={s.field}>
            넣을 글
            <TextArea
              maxRows={10}
              value={text}
              readOnly={!seen}
              spellCheck={false}
              onChange={(event) => {
                setEdited(true);
                write(event.currentTarget.value);
              }}
            />
          </label>
        </fieldset>
        {!!seen?.masked && <p className={s.problem}>{`비밀 값 ${seen.masked}곳을 가렸습니다.`}</p>}
        {unsure && seen && (
          <>
            <Banner
              tone="warn"
              actions={
                <>
                  <Button size="sm" disabled={asking} onClick={again}>
                    같은 작업 다시 확인
                  </Button>
                  <Button size="sm" disabled={asking} onClick={rewrite}>
                    다시 작성
                  </Button>
                </>
              }
            >
              {unconfirmed
                ? "미리 본 경로에 저장됐는지 알 수 없습니다. [같은 작업 다시 확인]으로 결과를 먼저 확인하세요."
                : "노트에 넣었는지 확인하지 못했습니다. 아래에 보이는 노트의 끝에 글이 있는지 먼저 보세요."}
            </Banner>
            {!unconfirmed && <NoteEnd path={seen.path} asking={asking} />}
          </>
        )}
        {problem && !(unsure && LOST.has(problem.code)) && (
          <div role="alert" className={s.reason}>
            <span>{reasonOf(problem)}</span>
            {step === "ready" &&
              problem.code !== SECRET_TITLE &&
              (complete(place) || (!named && place.kind === "new")) &&
              !placed(state) && (
                <Button size="sm" onClick={look}>
                  다시 확인
                </Button>
              )}
          </div>
        )}
      </div>
    </Dialog>
  );
}
