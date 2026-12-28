import { startTransition, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { OpenedContext, previousReading, rememberReading } from "../opened";
import { hasPrefix } from "./own";
import { prepareReading, type Reading } from "./read";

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
function needsTurns(text: string, at = 0) {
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
  const mounted = last.current?.reading;
  const closing = text.length > LONG && !open && !!cached && !!prior?.open;
  const { prepared, waiting, fallback } = useMemo(() => {
    const prepared = prepareReading(text, open, before);
    const waiting = closing || needsTurns(text, prepared.old?.text.length);
    // A completed slice can be ahead of the last committed answer. Keep its
    // selectable nodes only while the original text is still a prefix.
    const keepMounted =
      waiting && mounted?.chunks.length && (mounted === before ? !!prepared.old : hasPrefix(text, mounted.text));
    return { prepared, waiting, fallback: keepMounted ? mounted : undefined };
  }, [text, open, before, closing, mounted]);
  const pending = waiting ? prepared : undefined;
  const latest = useRef(pending);
  useLayoutEffect(() => {
    latest.current = pending;
  }, [pending]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: A finished read changes the base even when the next append still needs turns.
  useEffect(() => {
    if (!waiting || !latest.current) return;
    let target = latest.current;
    let checked = target;
    let steps = target.steps();
    const turn = () => {
      try {
        // Finish an append in progress so a steady stream cannot restart it forever. A replacement
        // cannot reuse those blocks, so stop reading the old answer at the very next slice.
        if (!latest.current) return;
        if (checked !== latest.current) {
          checked = latest.current;
          if (!hasPrefix(checked.text, target.text)) {
            target = checked;
            steps = target.steps();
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
    : prepared.old?.text.length === text.length && prior?.open === open
      ? prepared.old
      : prepared.read();
  useLayoutEffect(() => {
    if (!reading) return;
    last.current = { reading, open };
    if (slow.done) setSlow({});
    if (!open) completed.add(reading);
    rememberReading(opened, keep, text.length >= KEEP || needsTurns(text) ? reading : undefined);
  }, [reading, open, opened, keep, slow.done, text]);
  return reading ?? fallback;
}
