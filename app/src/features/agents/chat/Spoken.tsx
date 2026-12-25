import { createContext, type ReactNode, useCallback, useContext, useEffect, useRef, useState } from "react";
import s from "./Chat.module.css";

export const SAID_MS = 1500;
const SayContext = createContext<(words: string) => void>(() => {});

/** Tells a screen reader what became of a press, where only the name of the button changes. */
export const useSay = () => useContext(SayContext);

/** One box for all the buttons in it, and outside of the conversation, whose `aria-live` is off. */
export function Spoken({ children }: { children: ReactNode }): ReactNode {
  const [words, setWords] = useState("");
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const say = useCallback((next: string) => {
    // Words that are there already are read again only when something changes: a space that nobody hears.
    setWords((now) => (now === next ? `${next}\u00a0` : next));
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setWords(""), SAID_MS);
  }, []);
  return (
    <SayContext.Provider value={say}>
      {children}
      <div role="status" className={s.spoken}>
        {words}
      </div>
    </SayContext.Provider>
  );
}
