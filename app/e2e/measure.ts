/** What the measuring specs share. They compare builds, so they check no limit. */
import { randomUUID } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { loadavg } from "node:os";
import { basename, dirname, join } from "node:path";
import { chromium, type Page, type TestInfo } from "@playwright/test";
import type { Stack } from "./support";

/** Shorter runs prove the fixture only. */
export const SETS = Number(process.env.DEVBOX_MEASURE_SETS) || 3;
/** Fewer rounds only show that a spec works; a run of record leaves the variable unset. */
export const RUNS = Number(process.env.DEVBOX_MEASURE_RUNS) || 30;
export const WARMUP = 3;
export const WAIT_MS = 30_000;
/** A shell pane, in the terminal page or in the tabbed body. */
export const PANE = ":is([data-terminal-page], [data-workbench]) [data-terminal-session]";

type Target = { root: Element | null; text?: string; offset?: number; control?: Element | null };
declare global {
  interface Window {
    seen: (target: () => Target | undefined, wait?: number) => Promise<number | null>;
  }
}

/** Installed in each measuring page. A match must survive the paint, including its input target. */
export function installSeen() {
  // Reading the log's textContent twice per pending marker copies the whole answer.
  // Search backwards, carrying just enough of the following text to find a split marker.
  function lastText(root: Element, text: string) {
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    let suffix = "";
    for (let node = walker.lastChild(); node; node = walker.previousNode()) {
      const value = (node as Text).data;
      const seam = text.length > 1 ? value.slice(1 - text.length) + suffix : "";
      const split = seam.lastIndexOf(text);
      const at = split < 0 ? value.lastIndexOf(text) : value.length - (seam.length - suffix.length) + split;
      if (at < 0) {
        suffix = value.length >= text.length - 1 ? value.slice(0, text.length - 1) : seam.slice(0, text.length - 1);
        continue;
      }
      const range = document.createRange();
      range.setStart(node, at);
      let end = at + text.length;
      for (let last: Node | null = node; last; last = walker.nextNode()) {
        const length = (last as Text).length;
        if (end <= length) {
          range.setEnd(last, end);
          break;
        }
        end -= length;
      }
      // As before, compare the absolute position across the paint, including changes to earlier nodes.
      walker.currentNode = node;
      let start = at;
      for (let prior = walker.previousNode(); prior; prior = walker.previousNode()) start += (prior as Text).length;
      return { node, start, range };
    }
  }

  function visible(element: Element, rect: DOMRect, marker = false) {
    if (!element.checkVisibility({ visibilityProperty: true, opacityProperty: true })) return false;
    let left = Math.max(0, rect.left),
      right = Math.min(innerWidth, rect.right);
    let top = Math.max(0, rect.top),
      bottom = Math.min(innerHeight, rect.bottom);
    for (let parent: Element | null = element; parent; parent = parent.parentElement) {
      const style = getComputedStyle(parent);
      if (style.overflowX === "visible" && style.overflowY === "visible") continue;
      const box = parent.getBoundingClientRect();
      if (style.overflowX !== "visible") {
        left = Math.max(left, box.left + parent.clientLeft);
        right = Math.min(right, box.left + parent.clientLeft + parent.clientWidth);
      }
      if (style.overflowY !== "visible") {
        top = Math.max(top, box.top + parent.clientTop);
        bottom = Math.min(bottom, box.top + parent.clientTop + parent.clientHeight);
      }
    }
    if (marker && (bottom - top < rect.height / 2 || right - left < rect.width / 2)) return false;
    return right > left && bottom > top;
  }

  // A marker may span several highlighted text nodes. Walk back from the end of the last match.
  function match(target?: Target) {
    if (!target?.root?.isConnected) return;
    const { root, text, control } = target;
    if (
      control !== undefined &&
      (!control ||
        control.closest(':disabled,[inert],[aria-disabled="true"]') ||
        !visible(control, control.getBoundingClientRect()))
    )
      return;
    if (!text) return visible(root, root.getBoundingClientRect()) ? { node: root, control } : undefined;
    if (target.offset === undefined) {
      const found = lastText(root, text);
      if (found && [...found.range.getClientRects()].some((rect) => visible(found.node.parentElement!, rect, true)))
        return { node: found.node, control, start: found.start, text };
      return;
    }
    const content = root.textContent ?? "";
    const start = target.offset;
    if (start < 0 || !content.startsWith(text, start)) return;
    const end = start + text.length;
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    let remaining = content.length;
    const range = document.createRange();
    for (let node = walker.lastChild(); node; node = walker.previousNode()) {
      const previous = remaining;
      remaining -= node.nodeValue?.length ?? 0;
      if (remaining < end && end <= previous) range.setEnd(node, end - remaining);
      if (remaining > start) continue;
      range.setStart(node, start - remaining);
      if ([...range.getClientRects()].some((rect) => visible(node!.parentElement!, rect, true)))
        return { node, control, start, text };
      return;
    }
  }

  window.seen = function seen(target, wait = 30000) {
    return new Promise((resolve) => {
      let frame = 0,
        stopped = false;
      const done = (time: number | null) => {
        stopped = true;
        clearTimeout(timer);
        cancelAnimationFrame(frame);
        resolve(time);
      };
      const timer = setTimeout(() => done(null), wait);
      const check = () => {
        const before = match(target());
        if (!before) {
          frame = requestAnimationFrame(check);
          return;
        }
        const { port1, port2 } = new MessageChannel();
        port1.onmessage = () => {
          port1.close();
          if (stopped) return;
          const after = match(target());
          if (
            after &&
            after.node === before.node &&
            after.control === before.control &&
            after.start === before.start &&
            after.text === before.text
          )
            done(performance.now());
          else frame = requestAnimationFrame(check);
        };
        port2.postMessage(null);
      };
      frame = requestAnimationFrame(check);
    });
  };
}

/** The value at the rounded-up rank, as the performance plan defines p95. */
export const percentile = (values: number[], share: number) =>
  values.toSorted((a, b) => a - b)[Math.ceil(values.length * share) - 1] ?? Number.NaN;

export function beginSet() {
  const started = new Date().toISOString();
  const before = loadavg()[0];
  return <T>(samples: T[]) => ({ started, ended: new Date().toISOString(), load: [before, loadavg()[0]], samples });
}
export type Batch<T> = { started: string; ended: string; load: (number | undefined)[]; samples: T[] };
type Summary = {
  sets: (Batch<{ index: number; ms: number | null }> & {
    set: number;
    missing: number;
    p50: number | null;
    p95: number | null;
  })[];
  medianP50: number | null;
  medianP95: number | null;
  deferredSets: number;
};

/** Warm up once. A busy set still counts. */
export async function sampleSets<T>(measure: () => Promise<T>) {
  for (let run = 0; run < WARMUP; run++) await measure();
  const sets: Batch<T>[] = [];
  for (let set = 0; set < SETS; set++) {
    const finish = beginSet();
    const samples: T[] = [];
    for (let run = 0; run < RUNS; run++) samples.push(await measure());
    sets.push(finish(samples));
  }
  return sets;
}

export const isSample = (value: number | null): value is number =>
  value !== null && value >= 0 && Number.isFinite(value);

export function summarize<T extends number | null>(batches: Batch<T>[]): Summary;
export function summarize<T>(batches: Batch<T>[], select: (sample: T) => number | null): Summary;
export function summarize<T>(
  batches: Batch<T>[],
  select: (sample: T) => number | null = (sample) => sample as number | null,
) {
  const sets = batches.map(({ samples, ...context }, set) => {
    const values = samples.map(select);
    const valid = values.filter(isSample);
    const missing = values.length - valid.length;
    return {
      ...context,
      set,
      missing,
      p50: missing ? null : percentile(valid, 0.5),
      p95: missing ? null : percentile(valid, 0.95),
      samples: values.map((ms, index) => ({ index, ms })),
    };
  });
  const middle = (key: "p50" | "p95") =>
    sets.some((s) => s.missing)
      ? null
      : percentile(
          sets.map((s) => s[key]!),
          0.5,
        );
  return {
    sets,
    medianP50: middle("p50"),
    medianP95: middle("p95"),
    deferredSets: sets.filter((s) => s.missing).length,
  };
}

export async function attachJson(
  info: TestInfo,
  name: string,
  summary: Summary | Record<string, Summary>,
  details: object = {},
) {
  const dir = process.env.DEVBOX_MEASURE_DIR;
  if (!dir) throw new Error("Missing measurement run");
  const path = join(dir, `${name}.json`);
  const rows = "sets" in summary ? { [name]: summary } : summary;
  const data = {
    sha: basename(dirname(dir)),
    run: basename(dir),
    node: process.version,
    browser: chromium.executablePath().split("/").at(-3),
    warmup: WARMUP,
    testId: info.testId,
    rows,
    details,
  };
  writeFileSync(path, JSON.stringify(data) + "\n", { flag: "wx" });
  await info.attach(name, { path, contentType: "application/json" });
}

/** Waits until a pane is attached and has the keyboard. Returns its session and that time on the page's clock. */
export async function livePane(page: Page, wanted: { id?: string; not?: string }) {
  const pane = await page.waitForFunction(
    ({ selector, id, not }) => {
      for (const element of document.querySelectorAll<HTMLElement>(selector)) {
        const session = element.dataset.terminalSession;
        if (!session || (id && session !== id) || session === not) continue;
        if (element.querySelector('[role="status"]') || !element.contains(document.activeElement)) continue;
        return { session, at: performance.now() };
      }
      return null;
    },
    { selector: PANE, ...wanted },
    { timeout: WAIT_MS },
  );
  const value = await pane.jsonValue();
  if (!value) throw new Error("The pane was not ready");
  return value;
}

/** Resolves with the page's clock when `text` is on the pane's screen. Start it before typing. */
export const outputShown = (page: Page, session: string, text: string) =>
  page.evaluate(
    ({ selector, session, text, wait }) =>
      new Promise<number>((resolve, reject) => {
        const rows = document.querySelector(`${selector}[data-terminal-session="${session}"] .xterm-rows`);
        if (!rows) {
          reject(new Error("The pane has no rows"));
          return;
        }
        const check = () => {
          if (!rows.textContent?.includes(text)) return;
          observer.disconnect();
          clearTimeout(timer);
          resolve(performance.now());
        };
        const observer = new MutationObserver(check);
        const timer = setTimeout(() => {
          observer.disconnect();
          reject(new Error("The output did not appear"));
        }, wait);
        observer.observe(rows, { childList: true, characterData: true, subtree: true });
        check();
      }),
    { selector: PANE, session, text, wait: WAIT_MS },
  );

/** The script of the profile "Chat Fake" that lets an instruction's first word say what the tool does. */
export const useWords = (stack: Stack) => writeFileSync(stack.chatScript, JSON.stringify([{ on: "words" }]));

/** A conversation in a folder of its own, without a project. */
export async function startChat(stack: Stack, folder: string, title: string, prompt: string, profile = "chat") {
  mkdirSync(folder, { recursive: true });
  const target = { kind: "directory" as const, path: folder, projectId: null };
  const params = { requestId: randomUUID(), target, title, profile, prompt, mode: "chat" as const };
  return (await stack.rpc("agents.start", params)).id;
}

/** Compare the settled synthetic answer, retaining repeats even when the page coalesced updates. */
export function streamAnswer(text: string, expected: string, runs: number) {
  const marks = Array.from(text.matchAll(/⟦(\d+):\d+⟧/g));
  const intact = text.replace(/⟦(\d+):\d+⟧/g, (_, n) => "⟦" + n + ":$now⟧") === expected;
  const valid = intact && marks.length === runs && marks.every((m, i) => m[1] === String(i));
  return { bytes: Buffer.byteLength(text), intact, valid, markers: marks.length };
}
