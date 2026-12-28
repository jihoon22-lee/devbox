import { isolateHistory } from "@codemirror/commands";
import { type ReactNode, useEffect, useId, useRef, useState } from "react";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Banner, Button, Dialog } from "../../ui";
import { startedHere } from "../../workbench/input";
import { useKept } from "../../workbench/kept";
import { openTarget, requestFocus } from "../../workbench/open";
import { targetKey } from "../../workbench/target";
import { whenQuiet } from "../documents/composition";
import { activeEditors, cacheHiddenEdits, editorStates } from "../documents/editorStates";
import { fullText } from "../documents/outsideText";
import { useDocuments } from "../documents/store";
import { errorText } from "./actions";
import { noteKey, noteTarget, titleProblem } from "./notePaths";
import s from "./notes.module.css";
import { chosenView, useNoteViews } from "./noteViews";
import { childFolder, linkLabel, linkPlacement, NO_CURSOR, relativeLink, useSubPageAsk, whyNoSubPage } from "./subPage";
import { useWhyLocked, whyLocked } from "./whyLocked";

/** A sub-page that was made while its link could not go into the parent. */
interface Lost {
  parentId: string;
  parentPath: string;
  child: string;
  title: string;
}

/**
 * Puts the link to `child` at the cursor the parent `id` has now, as one step of its own for the
 * undo. Nothing when that document is gone or cannot be changed.
 */
function putLink(id: string, child: string, title: string): boolean {
  const store = useDocuments.getState();
  const parent = store.docs[id];
  if (!parent || whyLocked(parent.key.path)) return false;
  const view = activeEditors.get(id);
  const state = view?.state ?? editorStates.get(id);
  const linkChange = state?.facet(linkPlacement);
  if (!state || !linkChange || view?.state.readOnly) return false;
  const link = `[${linkLabel(title)}](${relativeLink(parent.key.path, child)})`;
  const change = state.update({ changes: linkChange(state, link), annotations: isolateHistory.of("full") });
  if (!change.docChanged) return false;
  if (view) view.dispatch(change);
  else {
    // A hidden parent has no view to report the change. The state goes in first, so that the
    // store's subscription finds the text already there.
    cacheHiddenEdits(id, [change]);
    store.dispatch(id, { type: "edit", text: fullText(change.state) });
  }
  return true;
}

/** `putLink`, after a composition in the parent. `done` is told once whether the link went in, mostly right away. */
function insertLink(id: string, child: string, title: string, done: (linked: boolean) => void) {
  const put = () => done(putLink(id, child, title));
  const view = activeEditors.get(id);
  // A parent that left the screen meanwhile still takes the link.
  if (view) whenQuiet(view, put, put);
  else put();
}

function SubPageDialog({
  open,
  onClose,
  onCreate,
  onCloseAutoFocus,
}: {
  open: boolean;
  onClose(): void;
  /** Rejects with what the dialog shows. */
  onCreate(title: string): Promise<void>;
  onCloseAutoFocus(event: Event): void;
}) {
  const id = useId();
  const [title, setTitle] = useState("");
  const [shown, setShown] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string>();
  if (open !== shown) {
    setShown(open);
    setTitle("");
    setFailure(undefined);
  }
  const sent = useRef(false);
  const problem = titleProblem(title);
  const submit = async () => {
    if (problem || sent.current) return;
    sent.current = true;
    setBusy(true);
    setFailure(undefined);
    try {
      await onCreate(title.trim());
    } catch (error) {
      setFailure(typeof error === "string" ? error : errorText(error));
    } finally {
      sent.current = false;
      setBusy(false);
    }
  };
  return (
    <Dialog
      open={open}
      // The answer is waited for: it has to reach the parent.
      onOpenChange={(next) => !next && !sent.current && onClose()}
      title="하위 페이지 추가"
      onCloseAutoFocus={onCloseAutoFocus}
      footer={
        <>
          <Button disabled={busy} onClick={onClose}>
            취소
          </Button>
          <Button variant="primary" disabled={!!problem || busy} onClick={() => void submit()}>
            만들기
          </Button>
        </>
      }
    >
      <form
        className={s.newNote}
        onSubmit={(event) => {
          event.preventDefault();
          void submit();
        }}
      >
        <div className={s.field}>
          <label htmlFor={id}>제목</label>
          <input
            id={id}
            value={title}
            readOnly={busy}
            spellCheck={false}
            aria-invalid={title && problem ? true : undefined}
            onChange={(event) => {
              setTitle(event.currentTarget.value);
              setFailure(undefined);
            }}
          />
          {title && problem && <span className={s.problem}>{problem}</span>}
        </div>
        {failure && <p role="alert">{failure}</p>}
      </form>
    </Dialog>
  );
}

/**
 * [하위 페이지 추가] of the note `path`: the button's reason and press, the dialog, and the line
 * that stays while a link could not be put in.
 */
export function useSubPage(path: string, popout: boolean, onOpen: (path: string) => void) {
  const { client } = useRpcSession();
  const reading = useNoteViews((views) => chosenView(views, path) === "read");
  const locked = useWhyLocked(path) ?? (reading ? NO_CURSOR : undefined);
  const docId = useDocuments((state) => state.find(noteKey(path))?.id);
  const [asking, setAsking] = useState(false);
  const [lost, setLost] = useKept<Lost[]>("subPage.lost", () => []);
  // The note opened in front while the dialog, which holds the focus, was still there.
  const made = useRef<string>(undefined);
  const asked = useSubPageAsk((state) => state.path === path);
  useEffect(() => {
    if (!asked) return;
    useSubPageAsk.setState({ path: undefined });
    setAsking(true);
  }, [asked]);

  // A popout takes no tabs: it goes on to the note.
  const openChild = (child: string, here: boolean) => {
    if (popout) onOpen(child);
    else openTarget(noteTarget(child), here ? {} : { show: "behind" });
  };

  const keep = (entry: Lost) => setLost((list) => [...list, entry]);
  const forget = (entry: Lost) => setLost((list) => list.filter((other) => other !== entry));

  const create = async (title: string) => {
    const reason = whyNoSubPage(path);
    const parent = useDocuments.getState().find(noteKey(path));
    if (reason || !parent) throw reason;
    const stayed = startedHere();
    const { path: child } = await client.call("notes.create", {
      folder: childFolder(parent.key.path),
      title,
      template: null,
    });
    useNoteViews.getState().settle(child, true);
    setAsking(false);
    insertLink(parent.id, child, title, (linked) => {
      if (linked) {
        const here = stayed();
        if (here && !popout) made.current = child;
        openChild(child, here);
      } else {
        // The path the parent has by now, in case it was renamed meanwhile.
        const parentPath = useDocuments.getState().docs[parent.id]?.key.path ?? parent.key.path;
        keep({ parentId: parent.id, parentPath, child, title });
      }
    });
  };

  const banner: ReactNode = lost
    .filter((entry) => entry.parentId === docId || entry.parentPath === path)
    .map((entry) => (
      <Banner
        key={entry.child}
        tone="warn"
        actions={
          <>
            <Button size="sm" onClick={() => openChild(entry.child, true)}>
              새 노트 열기
            </Button>
            <Button
              size="sm"
              disabled={!!locked}
              title={locked}
              onClick={() => {
                if (!docId) return;
                // Away before the link goes in, so that a second press cannot put it in twice.
                forget(entry);
                insertLink(docId, entry.child, entry.title, (linked) => !linked && keep(entry));
              }}
            >
              링크 다시 넣기
            </Button>
            <Button size="sm" variant="ghost" onClick={() => forget(entry)}>
              닫기
            </Button>
          </>
        }
      >
        ‘{childFolder(entry.child)}’ 노트를 만들었지만 링크를 넣지 못했습니다.
      </Banner>
    ));

  const dialog = (
    <SubPageDialog
      open={asking}
      onClose={() => setAsking(false)}
      onCreate={create}
      onCloseAutoFocus={(event) => {
        const child = made.current;
        made.current = undefined;
        if (!child) return;
        event.preventDefault();
        requestFocus(targetKey(noteTarget(child)));
      }}
    />
  );
  return {
    locked,
    ask: () => {
      if (!whyNoSubPage(path)) setAsking(true);
    },
    banner,
    dialog,
  };
}
