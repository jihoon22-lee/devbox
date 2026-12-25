import { startTransition, useEffect, useRef, useState } from "react";
import { type Reading, read, readSlowly } from "./read";

/** A closed text longer than this is first read in slices. */
const LONG = 256 * 1024;
const SLICE = 8;

/** Undefined while a long closed text is read for the first time. The reading lives only as long as the caller. */
export function useReading(text: string, open: boolean): Reading | undefined {
  const last = useRef<{ text: string; open: boolean; reading: Reading }>(undefined);
  const latest = useRef(text);
  latest.current = text;
  const [slow, setSlow] = useState<{ reading?: Reading; failed?: { error: unknown } }>({});
  // Thrown while drawing, where the boundary of the row can catch it.
  if (slow.failed) throw slow.failed.error;
  const before = last.current?.reading ?? slow.reading;
  const waiting = !before && !open && text.length > LONG;

  useEffect(() => {
    if (!waiting) return;
    const steps = readSlowly(latest.current, false);
    const turn = () => {
      try {
        const until = performance.now() + SLICE;
        let step = steps.next();
        while (!step.done && performance.now() < until) step = steps.next();
        if (step.done) {
          const reading = step.value;
          // React rests between the chunks while it draws them.
          startTransition(() => setSlow({ reading }));
        } else timer = setTimeout(turn, 0);
      } catch (error) {
        setSlow({ failed: { error } });
      }
    };
    let timer = setTimeout(turn, 0);
    return () => clearTimeout(timer);
  }, [waiting]);

  if (waiting) return undefined;
  if (last.current?.text !== text || last.current.open !== open)
    // What grew in the meantime is read on top of what is done.
    last.current = { text, open, reading: read(text, open, before) };
  return last.current.reading;
}
