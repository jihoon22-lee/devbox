import {
  createContext,
  type ReactNode,
  type RefObject,
  useCallback,
  useContext,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import type { ChatContent, QueueChange, QueuedInstruction } from "../../../rpc/gen/rpc";
import type { ButtonProps } from "../../../ui/Button";
import s from "./Chat.module.css";
import { contentText } from "./content";
import { useOpened } from "./opened";
import q from "./Queue.module.css";
import { PassingButton, ToComposerContext } from "./toComposer";

/** What the rows of the queue share. */
export interface QueueWork {
  /** `ChatStatus.row`. */
  status: number;
  /** The instructions that go out one after the other. */
  reserved: string[];
  /** The one that is to be looked for before anything else. */
  first?: string;
  /** Presses are ignored: there is no connection, or one is on its way, which is `busy`. */
  off: boolean;
  busy?: string;
  /** Does one thing at a time, and says under the list why it was refused. `run`: whether it changed the list. */
  press(key: string, run: () => Promise<unknown>): void;
  change(next: QueueChange): Promise<unknown>;
  takeBack(item: QueuedInstruction): Promise<unknown>;
  /** Looks for the instruction in the record of the tool. */
  check(instruction: string): Promise<void>;
  edit(item: QueuedInstruction): void;
  /** The instruction whose box takes the focus as it is drawn. */
  focused: RefObject<string | undefined>;
  /** What had the focus in the row of `instruction` goes away, or the row does. */
  passed(instruction: string): void;
}
export const QueueContext = createContext<QueueWork | null>(null);
export const useQueueWork = () => useContext(QueueContext)!;

export function QueueRow({ instruction, children }: { instruction: string; children: ReactNode }) {
  const { passed } = useQueueWork();
  const row = useRef<HTMLLIElement>(null);
  const pass = useCallback(() => passed(instruction), [passed, instruction]);
  useLayoutEffect(() => {
    const el = row.current;
    // Runs while the row is still in the document.
    return () => {
      if (el?.contains(document.activeElement)) pass();
    };
  }, [pass]);
  return (
    <li ref={row} tabIndex={-1} data-instruction={instruction}>
      {/* The row takes the focus of a button that goes away. */}
      <ToComposerContext.Provider value={pass}>{children}</ToComposerContext.Provider>
    </li>
  );
}

/** `waits`: what it is called while its press is on its way. `at`: the instruction it is for. */
export function QueueButton({
  name,
  waits,
  at = "",
  off,
  run,
  ...props
}: Omit<ButtonProps, "ref" | "name" | "disabled" | "onClick" | "children"> & {
  name: string;
  waits: string;
  at?: string;
  off?: boolean;
  run(): Promise<unknown>;
}) {
  const work = useQueueWork();
  const key = `${at}:${name}`;
  return (
    <PassingButton {...props} size="sm" off={off || work.off} onClick={() => work.press(key, run)}>
      {work.busy === key ? waits : name}
    </PassingButton>
  );
}

const SHOWN = 600;
function startOf(text: string): string {
  if (text.length <= SHOWN) return text;
  // Not between the two halves of a character.
  const end = (text.charCodeAt(SHOWN - 1) & 0xfc00) === 0xd800 ? SHOWN - 1 : SHOWN;
  return `${text.slice(0, end)}…`;
}

/**
 * An instruction on one line: when its turn comes, its beginning or all of it, and what can be done with it.
 * `children` gets the ID of the text.
 */
export function QueueText({
  instruction,
  content,
  says,
  children,
}: {
  instruction: string;
  content: ChatContent;
  /** Where it is, in a word or two. */
  says?: string;
  children(text: string): ReactNode;
}) {
  const order = useQueueWork().reserved.indexOf(instruction) + 1;
  const id = useId();
  const [all, setAll] = useOpened(`queue:${instruction}`, false);
  const [over, setOver] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const text = contentText(content);
  const start = startOf(text);
  // biome-ignore lint/correctness/useExhaustiveDependencies: Another text can be longer in a box of the same size.
  useLayoutEffect(() => {
    const el = box.current;
    if (!el || all) return;
    const measure = () => setOver(el.scrollWidth > el.clientWidth + 1);
    measure();
    const sizes = new ResizeObserver(measure);
    sizes.observe(el);
    return () => sizes.disconnect();
  }, [all, start]);
  return (
    <div className={q.row}>
      {order > 0 && (
        <span className={s.state} data-order>
          {order}
        </span>
      )}
      {content.type === "command" && <span className={s.state}>명령</span>}
      <div ref={box} id={id} className={all ? q.whole : q.start}>
        {all ? text : start}
      </div>
      {says && <span className={s.state}>{says}</span>}
      <div className={q.ways}>
        {!all && (over || start !== text || text.trim().includes("\n")) && (
          <PassingButton size="sm" aria-describedby={id} onClick={() => setAll(true)}>
            모두 보기
          </PassingButton>
        )}
        {children(id)}
      </div>
    </div>
  );
}
