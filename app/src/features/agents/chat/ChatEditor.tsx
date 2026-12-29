import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { type ReactNode, type Ref, useEffect, useImperativeHandle, useLayoutEffect, useRef } from "react";
import { Button } from "../../../ui";
import { usePreferences } from "../../settings/preferences";
import { composeKeys } from "../detail/composeKey";
import { activeEditors, type Input } from "../detail/draftInput";
import {
  composingDrafts,
  type Draft,
  draftOf,
  finishEditorInput,
  type Mark,
  sharedDraft,
  stampOf,
  useDrafts,
} from "../detail/drafts";
import s from "./Chat.module.css";
import { commandMark, markWhole, setMark } from "./editor/commandMark";
import { editorExtensions, newSettings, taken } from "./editor/extensions";
import { closeList, leaveSuggestions, listShown, pickSuggestion, suggestList } from "./editor/suggestList";
import type { SuggestNow, SuggestSource } from "./suggest";

export interface ChatEditorHandle {
  /** Of a button. The same way as the keys. */
  submit(): void;
  focus(): void;
  composing(): boolean;
}
interface Opened extends ChatEditorHandle {
  settings(placeholder: string, commands: readonly string[], suggest: readonly SuggestSource[]): void;
  /** Takes the mark off: the command goes out as a text. */
  asText(): void;
  /** The focus went elsewhere: nothing is looked for any more. */
  leave(): void;
  close(): void;
}

/** What was put behind `held`, or nothing if `text` is another one. `appendLast` drops line breaks at the end of `held`. */
function putBehind(held: string, text: string): string | undefined {
  if (text.startsWith(held)) return text.slice(held.length);
  const words = held.replace(/\n+$/, "");
  const more = text.slice(words.length);
  return text.startsWith(words) && (!words || more.startsWith("\n")) ? more : undefined;
}

/**
 * The editor of one task's draft. Every change goes to the store at once, also a letter that is still
 * being composed, so that the store always holds all that is on screen.
 */
function openEditor(
  parent: HTMLElement,
  /** Where the list of candidates is put. */
  list: HTMLElement,
  task: string,
  onSubmit: () => void,
  onSuggest: (now: SuggestNow | undefined) => void,
): Opened {
  const first = draftOf(task);
  /** The stored draft as this editor last read or wrote it. */
  let stored: Pick<Draft, "text" | "version"> = first;
  /**
   * What came in from outside during a composition. The editor cannot take it before the composition
   * is over, so until then it is written behind the editor's own text.
   */
  let tail = "";
  let composing = false;
  let syllable: Input | undefined;
  const finish = () => {
    const initial = syllable;
    syllable = undefined;
    if (!initial) return;
    // Unmounting or starting another syllable can interrupt the IME
    // without a compositionend event for the previous selection.
    initial.interrupted = composing;
    finishEditorInput(task, initial);
  };
  /** The last letters reach the editor's state only after the event that ends a composition. */
  let ending: ReturnType<typeof setTimeout> | undefined;
  let writing = false;
  /** How often another text was taken in, and how often it had been as the mouse button last went down. */
  let taking = 0;
  let pressed: number | undefined;

  const write = () => {
    const own = view.state.doc.toString();
    const between = own && tail && !own.endsWith("\n") && !tail.startsWith("\n") ? "\n" : "";
    const mark: Mark = own || !tail ? view.state.field(commandMark) : { origin: "outside" };
    writing = true;
    useDrafts.getState().write(task, own + between + tail, mark, syllable);
    writing = false;
    stored = draftOf(task);
  };
  const view = new EditorView({
    parent,
    state: EditorState.create({
      doc: first.text,
      selection: { anchor: first.text.length },
      // The keys of the list come before those of the text.
      extensions: [suggestList(list, onSuggest), editorExtensions(first, write)],
    }),
    scrollTo: EditorView.scrollIntoView(first.text.length),
  });
  const take = (cursorToEnd: boolean) => {
    const now = draftOf(task);
    stored = now;
    tail = "";
    if (now.text !== view.state.doc.toString()) taking++;
    const spec = taken(view.state, now, cursorToEnd);
    if (spec) view.dispatch(spec);
  };
  const unsubscribe = useDrafts.subscribe(() => {
    if (writing || (useDrafts.getState().revisions[task] ?? 0) === stored.version) return;
    if (!composing && ending === undefined) return take(true);
    const now = draftOf(task);
    const more = putBehind(stored.text, now.text);
    stored = now;
    // Another text altogether: the one that is being written stays.
    if (more === undefined) return write();
    tail += more;
  });

  const keys = composeKeys({
    enterSends: () => usePreferences.getState().enterSends,
    send() {
      // It would go out with a text the user has not seen yet.
      if (tail) return;
      // All letters are in by now: an answer that empties the draft is taken like any other change.
      clearTimeout(ending);
      ending = undefined;
      finish();
      // A list that comes later must not open over a text that is on its way.
      leaveSuggestions(view);
      const spec = markWhole(view.state);
      if (spec) view.dispatch(spec);
      onSubmit();
    },
    menuOpen: () => listShown(view.state),
    pick: () => void pickSuggestion(view),
    close: () => void closeList(view),
  });
  const closed = new AbortController();
  // While capturing: CodeMirror gives no keys to its handlers during a composition.
  const on = <K extends keyof HTMLElementEventMap>(type: K, does: (event: HTMLElementEventMap[K]) => void) =>
    view.contentDOM.addEventListener(type, does, { capture: true, signal: closed.signal });
  // Of a click on a candidate: its text would go in under the syllable, which the input method still holds and
  // would write once more, and no event would tell that the composition is over.
  const hold = (event: Event) => {
    if (!composing) return;
    event.preventDefault();
    event.stopPropagation();
  };
  list.addEventListener("mousedown", hold, { capture: true, signal: closed.signal });
  on("keydown", (event) => {
    const { key, code, keyCode, isComposing, repeat, ctrlKey, shiftKey, altKey, metaKey } = event;
    const pressed = { key, code, keyCode, isComposing, repeat, ctrlKey, shiftKey, altKey, metaKey };
    if (keys.down(pressed).prevent) event.preventDefault();
  });
  on("keyup", keys.up);
  on("blur", keys.blur);
  on("compositionstart", () => {
    // A press waiting for the previous syllable cannot send this one.
    if (syllable) keys.reset();
    finish();
    syllable = { text: draftOf(task).text, stamp: stampOf(task), editor: true, saved: sharedDraft(task) === "same" };
    activeEditors.set(task, syllable);
    composingDrafts.add(task);
    composing = true;
    keys.compositionStart();
  });
  on("compositionend", () => {
    composing = false;
    // Before the tail is taken in, so that a send that waited still meets it.
    keys.compositionEnd();
    clearTimeout(ending);
    ending = setTimeout(() => {
      ending = undefined;
      // Otherwise the next syllable is on its way already.
      if (!composing) {
        finish();
        take(false);
      }
    }, 0);
  });
  const page = { capture: true, signal: closed.signal };
  parent.ownerDocument.addEventListener("pointerdown", () => void (pressed = taking), page);
  parent.ownerDocument.addEventListener("keydown", () => void (pressed = undefined), page);
  return {
    composing: () => composing,
    submit() {
      // The click ends a press that began before the text now in the box was there to be seen.
      if (pressed === undefined || pressed === taking) keys.submit();
    },
    focus() {
      view.focus();
      // CodeMirror leaves the page where it is, and a low pane may scroll as a whole.
      (parent.closest("form") ?? parent).scrollIntoView?.({ block: "nearest" });
    },
    settings: (...settings) => view.dispatch(newSettings(...settings)),
    asText() {
      // The next Enter would complete it to a command again.
      leaveSuggestions(view);
      view.dispatch({ effects: setMark.of({ origin: "outside" }) });
      view.focus();
    },
    leave: () => leaveSuggestions(view),
    close() {
      leaveSuggestions(view);
      closed.abort();
      unsubscribe();
      clearTimeout(ending);
      finish();
      keys.reset();
      view.destroy();
    },
  };
}

const NONE: readonly SuggestSource[] = [];

/** Where the instructions of a conversation are written. Draw it with `key={task}`: one editor, one task. */
export function ChatEditor({
  ref,
  task,
  placeholder,
  commands,
  outAsText = false,
  suggest = NONE,
  onSuggest,
  focusRequest,
  onSubmit,
  onFiles,
  besideCommand = false,
  children,
}: {
  ref?: Ref<ChatEditorHandle>;
  /** Whose draft it is. */
  task: string;
  placeholder: string;
  /** The names that can be marked, none while the tool has not told them. */
  commands: readonly string[];
  /** The draft goes out as a text whatever its mark says, so the mark is not shown. */
  outAsText?: boolean;
  /**
   * Where candidates come from. The first one with a part at the cursor is the only one asked. Has to stay the
   * same array while the sources do: another one is a list told anew, is searched at once, and `onSuggest` hears
   * of it. With a new one at each drawing that never ends, and no candidate can be picked.
   */
  suggest?: readonly SuggestSource[];
  /** The last search, while the cursor stays in its word: also after Esc closed the list. */
  onSuggest?(now: SuggestNow | undefined): void;
  focusRequest?: number;
  /** Once per press. What to send is `draftOf(task)`. */
  onSubmit(): void;
  onFiles?(files: File[]): void;
  /** What stands under the box. The line that names the command takes its place, unless `besideCommand`. */
  children?: ReactNode;
  besideCommand?: boolean;
}): ReactNode {
  const box = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const editor = useRef<Opened>(null);
  const marked = useDrafts(() => draftOf(task).command);
  // The one of the last drawing, also for a send that waited for a composition: what the screen said at the press is
  // for the caller to keep.
  const latest = useRef(onSubmit);
  latest.current = onSubmit;
  const told = useRef(onSuggest);
  told.current = onSuggest;
  useLayoutEffect(() => {
    const opened = openEditor(
      box.current!,
      list.current!,
      task,
      () => latest.current(),
      (now) => told.current?.(now),
    );
    editor.current = opened;
    return () => {
      editor.current = null;
      opened.close();
    };
  }, [task]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the editor of another task needs them too.
  useLayoutEffect(
    () => editor.current?.settings(placeholder, commands, suggest),
    [task, placeholder, commands, suggest],
  );
  /** The command the draft goes out as. */
  const command = outAsText ? undefined : marked;
  useImperativeHandle(
    ref,
    () => ({
      submit: () => editor.current?.submit(),
      focus: () => editor.current?.focus(),
      composing: () => !!editor.current?.composing(),
    }),
    [],
  );
  useEffect(() => {
    if (focusRequest !== undefined) editor.current?.focus();
  }, [focusRequest]);
  return (
    <div
      className={s.write}
      onPasteCapture={(event) => {
        const data = event.clipboardData;
        if (!data.files?.length) return;
        onFiles?.(Array.from(data.files));
        // CodeMirror handles the plain text of a mixed paste itself.
        if (!data.getData("text/plain")) {
          event.preventDefault();
          event.stopPropagation();
        }
      }}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) editor.current?.leave();
      }}
    >
      <div ref={box} className={s.editor} data-as-text={outAsText || undefined}>
        <div ref={list} className={s.list} />
      </div>
      {command !== undefined && (
        <p role="status">
          명령으로 보냅니다: /{command}{" "}
          <Button
            size="sm"
            // The focus stays where the text is.
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => editor.current?.asText()}
          >
            글로 바꾸기
          </Button>
        </p>
      )}
      {(command === undefined || besideCommand) && children}
    </div>
  );
}
