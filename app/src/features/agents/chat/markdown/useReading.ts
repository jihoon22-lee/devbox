import { startTransition, useContext, useEffect, useLayoutEffect, useRef, useState } from "react";
import { OpenedContext, previousReading, rememberReading } from "../opened";
import { hasPrefix } from "./own";
import { type Reading, read, readSlowly } from "./read";

/** A large unread portion is read in slices, even if the answer is still open. */
const LONG = 256 * 1024;
const KEEP = 64 * 1024;
const LINES = 8192;
const SLICE = 8;
// The same bytes are read differently while an unfinished delimiter is still arriving.
// The bounded cache in opened.ts owns the reading, this marker does not extend its lifetime.
const completed = new WeakSet<Reading>();

interface Last {
  reading: Reading;
  open: boolean;
}

/** A shorter answer can still hold thousands of small blocks. Count only new lines, up to the limit. */
function needsTurns(text: string, before: Reading | undefined) {
  if (text.length < LINES) return false;
  let at = before && hasPrefix(text, before.text) ? before.text.length : 0;
  if (text.length - at > LONG) return true;
  if (text.length - at < LINES) return false;
  for (let lines = 0; lines < LINES; lines++) {
    at = text.indexOf("\n", at) + 1;
    if (!at) return false;
  }
  return true;
}

/** A returning row resumes the most recent parse for the same task and position. */
export function useReading(text: string, open: boolean, keep: string): Reading | undefined {
  const opened = useContext(OpenedContext);
  const last = useRef<Last>(undefined);
  const [slow, setSlow] = useState<{ done?: Last; failed?: { error: unknown } }>({});
  // Thrown while drawing, where the boundary of the row can catch it.
  if (slow.failed) throw slow.failed.error;
  const cached = !last.current && !slow.done && text.length >= LINES ? previousReading(opened, keep) : undefined;
  const prior = slow.done ?? last.current ?? (cached && { reading: cached, open: !completed.has(cached) });
  const before = prior?.reading;
  const waiting = (text.length > LONG && !open && !!cached && prior?.open) || needsTurns(text, before);
  const latest = useRef({ text, open });
  useLayoutEffect(() => {
    latest.current = { text, open };
  }, [text, open]);

  useEffect(() => {
    if (!waiting) return;
    let target = latest.current;
    let checked = target;
    let steps = readSlowly(target.text, target.open, before);
    const turn = () => {
      try {
        // Finish an append in progress so a steady stream cannot restart it forever. A replacement
        // cannot reuse those blocks, so stop reading the old answer at the very next slice.
        if (checked !== latest.current) {
          checked = latest.current;
          if (!hasPrefix(checked.text, target.text)) {
            target = checked;
            steps = readSlowly(target.text, target.open, before);
          }
        }
        const until = performance.now() + SLICE;
        let step = steps.next();
        while (!step.done && performance.now() < until) step = steps.next();
        if (step.done) {
          const reading = step.value;
          // React rests between the chunks while it draws them.
          startTransition(() => setSlow({ done: { reading, open: target.open } }));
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
    rememberReading(opened, keep, text.length >= KEEP || needsTurns(text, undefined) ? reading : undefined);
  }, [reading, open, opened, keep, slow.done, text]);
  // Keep the committed nodes (and the browser's selection) only for a verified append.
  const mounted = last.current?.reading;
  // One without a word would leave a row that can be selected and has nothing to copy.
  return reading ?? (mounted?.chunks.length && hasPrefix(text, mounted.text) ? mounted : undefined);
}
