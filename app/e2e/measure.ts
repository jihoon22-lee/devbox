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
