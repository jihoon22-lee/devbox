import { useEffect, useRef, useState } from "react";
import { useRpcQuery } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button, Dialog } from "../../ui";
import { requestFocus } from "../../workbench/open";
import { targetKey } from "../../workbench/target";
import { createNote, errorText, showError } from "./actions";
import { type NewNote, NewNoteFields } from "./NewNoteFields";
import { noteTarget, titleProblem } from "./notePaths";
import s from "./notes.module.css";

const EMPTY: NewNote = { title: "", folder: "", template: null };

/** "템플릿으로 노트 만들기", open while `folder` (the one first chosen in it) is not `null`. */
export function CreateFromTemplate({ folder, onClose }: { folder: string | null; onClose(): void }) {
  const { client } = useRpcSession();
  const [value, setValue] = useState(EMPTY);
  const [shown, setShown] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string>();
  if (folder !== shown) {
    setShown(folder);
    setValue({ ...EMPTY, folder: folder ?? "" });
    setBusy(false);
    setFailure(undefined);
  }
  // An answer belongs to the opening that asked: one that was left neither closes nor fills a later one.
  const opening = useRef(0);
  const sent = useRef<number>(undefined);
  // The note opened in front while the dialog, which holds the focus, was still there.
  const made = useRef<string>(undefined);
  const form = useRef<HTMLFormElement>(null);
  // The locked title lost the focus: after a refusal it is where the user goes on.
  useEffect(() => {
    if (failure && !busy) form.current?.querySelector("input")?.focus();
  }, [failure, busy]);
  useEffect(() => {
    if (folder === null) return;
    return () => {
      opening.current += 1;
    };
  }, [folder]);
  const templates = useRpcQuery("notes.templates", {}, { enabled: folder !== null });
  const template = value.template ?? templates.data?.items[0]?.name ?? null;
  const ready = template !== null && !titleProblem(value.title) && !busy;

  const submit = async () => {
    const asked = opening.current;
    if (!ready || sent.current === asked) return;
    sent.current = asked;
    setBusy(true);
    setFailure(undefined);
    let failed = false;
    const path = await createNote(
      client,
      value.folder,
      { title: value.title.trim(), template },
      (error) => {
        failed = true;
        if (opening.current === asked) setFailure(errorText(error));
        else showError(error);
      },
      () => opening.current === asked,
    );
    if (opening.current !== asked) return;
    sent.current = undefined;
    setBusy(false);
    if (failed) return;
    made.current = path;
    onClose();
  };

  return (
    <Dialog
      open={folder !== null}
      onOpenChange={(open) => !open && onClose()}
      title="템플릿으로 노트 만들기"
      onCloseAutoFocus={(event) => {
        const path = made.current;
        made.current = undefined;
        if (!path) return;
        event.preventDefault();
        requestFocus(targetKey(noteTarget(path)));
      }}
      footer={
        <>
          <Button onClick={onClose}>취소</Button>
          <Button variant="primary" disabled={!ready} onClick={() => void submit()}>
            만들기
          </Button>
        </>
      }
    >
      <form
        ref={form}
        className={s.newNote}
        onSubmit={(event) => {
          event.preventDefault();
          void submit();
        }}
      >
        <fieldset className={s.lock} disabled={busy}>
          <NewNoteFields
            value={{ ...value, template }}
            onChange={(next) => {
              setValue(next);
              setFailure(undefined);
            }}
          />
        </fieldset>
        {failure && <p role="alert">{failure}</p>}
      </form>
    </Dialog>
  );
}
