/** What the measuring specs share. They compare builds, so they check no limit. */
import { randomUUID } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import type { Page, TestInfo } from "@playwright/test";
import type { Stack } from "./support";

/** A run that alternates two builds takes one set at a time. */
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

/** Warms up, then returns the samples of each set. */
export async function sampleSets<T>(measure: () => Promise<T>, count = SETS) {
  for (let run = 0; run < WARMUP; run++) await measure();
  const sets: T[][] = [];
  for (let set = 0; set < count; set++) {
    const samples: T[] = [];
    for (let run = 0; run < RUNS; run++) samples.push(await measure());
    sets.push(samples);
  }
  return sets;
}

export async function attachJson(info: TestInfo, name: string, value: unknown) {
  const path = info.outputPath(`${name}.json`);
  writeFileSync(path, `${JSON.stringify(value, null, 2)}\n`);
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

/** Below zero a clock was set back in between. */
export const isSample = (value: number | null): value is number => value !== null && value >= 0 && value <= WAIT_MS;

/** A set in which something did not appear in time is put off: it must not pass for a fast one. */
export function summarize(sets: (number | null)[][]) {
  const each = sets.map((set) => {
    const seen = set.filter(isSample);
    if (!set.length || seen.length < set.length) return { deferred: true, missing: set.length - seen.length };
    return { deferred: false, p50: percentile(seen, 0.5), p95: percentile(seen, 0.95) };
  });
  const whole = each.filter((set) => !set.deferred);
  const middle = (key: "p50" | "p95") => {
    const values = whole.map((set) => set[key] as number);
    return values.length ? percentile(values, 0.5) : null;
  };
  return {
    deferredSets: each.length - whole.length,
    medianP50: middle("p50"),
    medianP95: middle("p95"),
    sets: each,
    samples: sets,
  };
}
