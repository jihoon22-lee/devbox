import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { type ReactNode, type Ref, useEffect, useImperativeHandle, useLayoutEffect, useRef } from "react";
import { Button } from "../../../ui";
import { usePreferences } from "../../settings/preferences";
import { composeKeys } from "../detail/composeKey";
import { type Draft, draftOf, type Mark, useDrafts } from "../detail/drafts";
import s from "./Chat.module.css";
import { commandMark, markWhole, setMark } from "./editor/commandMark";
import { editorExtensions, newSettings, taken } from "./editor/extensions";

export interface ChatEditorHandle {
  /** Of a button. The same way as the keys. */
  submit(): void;
  focus(): void;
}
interface Opened extends ChatEditorHandle {
  settings(placeholder: string, commands: readonly string[]): void;
  /** Takes the mark off: the command goes out as a text. */
  asText(): void;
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
function openEditor(parent: HTMLElement, task: string, onSubmit: () => void): Opened {
  const first = draftOf(task);
  /** The stored draft as this editor last read or wrote it. */
  let stored: Pick<Draft, "text" | "version"> = first;
  /**
   * What came in from outside during a composition. The editor cannot take it before the composition
   * is over, so until then it is written behind the editor's own text.
   */
  let tail = "";
  let composing = false;
  /** The last letters reach the editor's state only after the event that ends a composition. */
  let ending: ReturnType<typeof setTimeout> | undefined;

  const write = () => {
    const own = view.state.doc.toString();
    const between = own && tail && !own.endsWith("\n") && !tail.startsWith("\n") ? "\n" : "";
    const mark: Mark = own || !tail ? view.state.field(commandMark) : { origin: "outside" };
    stored = { text: own + between + tail, version: stored.version + 1 };
    useDrafts.getState().write(task, stored.text, mark);
  };
  const view = new EditorView({
    parent,
    state: EditorState.create({
      doc: first.text,
      selection: { anchor: first.text.length },
      extensions: editorExtensions(first, write),
    }),
    scrollTo: EditorView.scrollIntoView(first.text.length),
  });
  const take = (cursorToEnd: boolean) => {
    const now = draftOf(task);
    stored = now;
    tail = "";
    const spec = taken(view.state, now, cursorToEnd);
    if (spec) view.dispatch(spec);
  };
  const unsubscribe = useDrafts.subscribe(() => {
    // Nothing new, or what this editor just wrote.
    if ((useDrafts.getState().revisions[task] ?? 0) === stored.version) return;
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
      const spec = markWhole(view.state);
      if (spec) view.dispatch(spec);
      onSubmit();
    },
  });
  const closed = new AbortController();
  // While capturing: CodeMirror gives no keys to its handlers during a composition.
  const on = <K extends keyof HTMLElementEventMap>(type: K, does: (event: HTMLElementEventMap[K]) => void) =>
    view.contentDOM.addEventListener(type, does, { capture: true, signal: closed.signal });
  on("keydown", (event) => {
    const { key, code, keyCode, isComposing, repeat, ctrlKey, shiftKey, altKey, metaKey } = event;
    const pressed = { key, code, keyCode, isComposing, repeat, ctrlKey, shiftKey, altKey, metaKey };
    if (keys.down(pressed).prevent) event.preventDefault();
  });
  on("keyup", keys.up);
  on("blur", keys.blur);
  on("compositionstart", () => {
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
      if (!composing) take(false);
    }, 0);
  });
  return {
    submit: keys.submit,
    focus: () => view.focus(),
    settings: (placeholder, commands) => view.dispatch(newSettings(placeholder, commands)),
    asText() {
      view.dispatch({ effects: setMark.of({ origin: "outside" }) });
      view.focus();
    },
    close() {
      closed.abort();
      unsubscribe();
      clearTimeout(ending);
      keys.reset();
      view.destroy();
    },
  };
}

/** Where the instructions of a conversation are written. Draw it with `key={task}`: one editor, one task. */
export function ChatEditor({
  ref,
  task,
  placeholder,
  commands,
  focusRequest,
  onSubmit,
}: {
  ref?: Ref<ChatEditorHandle>;
  /** Whose draft it is. */
  task: string;
  placeholder: string;
  /** The names that can be marked, none while the tool has not told them. */
  commands: readonly string[];
  focusRequest?: number;
  /** Once per press. What to send is `draftOf(task)`. */
  onSubmit(): void;
}): ReactNode {
  const box = useRef<HTMLDivElement>(null);
  const editor = useRef<Opened>(null);
  const marked = useDrafts(() => draftOf(task).command);
  // A send that waited runs as the screen is then, not as it was at the press.
  const latest = useRef(onSubmit);
  latest.current = onSubmit;
  useLayoutEffect(() => {
    const opened = openEditor(box.current!, task, () => latest.current());
    editor.current = opened;
    return () => {
      editor.current = null;
      opened.close();
    };
  }, [task]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the editor of another task needs them too.
  useLayoutEffect(() => editor.current?.settings(placeholder, commands), [task, placeholder, commands]);
  useImperativeHandle(
    ref,
    () => ({ submit: () => editor.current?.submit(), focus: () => editor.current?.focus() }),
    [],
  );
  useEffect(() => {
    if (focusRequest !== undefined) editor.current?.focus();
  }, [focusRequest]);
  return (
    <div className={s.write}>
      <div ref={box} className={s.editor} />
      {marked !== undefined && (
        <p role="status">
          명령으로 보냅니다: /{marked}{" "}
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
    </div>
  );
}
