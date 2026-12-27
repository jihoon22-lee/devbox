import { startTransition, useContext, useEffect, useLayoutEffect, useRef, useState } from "react";
import { OpenedContext, previousReading, rememberReading } from "../opened";
import { type Reading, read, readSlowly } from "./read";

/** A large unread portion is read in slices, even if the answer is still open. */
const LONG = 256 * 1024;
const SLICE = 8;
// The same bytes are read differently while an unfinished delimiter is still arriving.
// The bounded cache in opened.ts owns the reading, this marker does not extend its lifetime.
const completed = new WeakSet<Reading>();

interface Last {
  reading: Reading;
  open: boolean;
}

/** A returning row resumes the most recent parse for the same task and position. */
export function useReading(text: string, open: boolean, keep: string): Reading | undefined {
  const opened = useContext(OpenedContext);
  const last = useRef<Last>(undefined);
  const [slow, setSlow] = useState<{ done?: Last; failed?: { error: unknown } }>({});
  // Thrown while drawing, where the boundary of the row can catch it.
  if (slow.failed) throw slow.failed.error;
  const cached = !last.current && !slow.done && text.length >= 64 * 1024 ? previousReading(opened, keep) : undefined;
  const prior = slow.done ?? last.current ?? (cached && { reading: cached, open: !completed.has(cached) });
  const before = prior?.reading;
  const waiting =
    text.length > LONG &&
    (!before ||
      (!open && !!cached && prior?.open) ||
      text.length - before.text.length > LONG ||
      !text.startsWith(before.text));
  const latest = useRef({ text, open });
  latest.current = { text, open };

  useEffect(() => {
    if (!waiting) return;
    const { text, open } = latest.current;
    const steps = readSlowly(text, open, before);
    const turn = () => {
      try {
        const until = performance.now() + SLICE;
        let step = steps.next();
        while (!step.done && performance.now() < until) step = steps.next();
        if (step.done) {
          const reading = step.value;
          // React rests between the chunks while it draws them.
          startTransition(() => setSlow({ done: { reading, open } }));
        } else timer = setTimeout(turn, 0);
      } catch (error) {
        setSlow({ failed: { error } });
      }
    };
    let timer = setTimeout(turn, 0);
    return () => clearTimeout(timer);
  }, [waiting, before]);

  const reading = waiting
    ? undefined
    : prior && prior.reading.text === text && prior.open === open
      ? prior.reading
      : read(text, open, before);
  useLayoutEffect(() => {
    if (!reading) return;
    last.current = { reading, open };
    if (slow.done) setSlow({});
    if (!open) completed.add(reading);
    rememberReading(opened, keep, text.length >= 64 * 1024 ? reading : undefined);
  }, [reading, open, opened, keep, slow.done, text.length]);
  // Keep the committed nodes (and the browser's selection) only for a verified append.
  const mounted = last.current?.reading;
  // One without a word would leave a row that can be selected and has nothing to copy.
  return reading ?? (mounted?.chunks.length && text.startsWith(mounted.text) ? mounted : undefined);
}
