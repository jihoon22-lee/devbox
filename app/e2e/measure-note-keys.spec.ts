import { mkdirSync, writeFileSync } from "node:fs";
import { loadavg } from "node:os";
import { dirname, join } from "node:path";
import type { EditorView } from "@codemirror/view";
import type { Page } from "@playwright/test";
import { bigNote, PICTURE, typingPlace } from "./big-note";
import { Ime } from "./ime";
import { attachJson, percentile, RUNS, SETS, WAIT_MS, WARMUP } from "./measure";
import { expect, test } from "./support";

// Compares builds, so it checks no limit and the normal E2E run skips it. Set DEVBOX_MEASURE=1 to run it.
test.skip(!process.env.DEVBOX_MEASURE, "측정할 때만 실행한다");

// The last one stays 1 KiB under what the app opens for editing.
const SIZES = [32 * 1024, 256 * 1024, 2 * 1024 * 1024 - 1024];
const KINDS = ["latin", "hangul", "표의 칸"] as const;
type Kind = (typeof KINDS)[number];
const BUSY = 6;
const RETRIES = 3;

declare global {
  interface Window {
    noteKeys: { kind?: Kind; starts: number[]; ends: number[] };
  }
}

/** Times a key from its event to the first moment after the next screen is drawn. */
function watchKeys() {
  window.noteKeys = { starts: [], ends: [] };
  const started = (at: number) => {
    const keys = window.noteKeys;
    keys.starts.push(at);
    requestAnimationFrame(() => {
      // Delivered after that frame's style, layout and paint.
      const channel = new MessageChannel();
      channel.port1.onmessage = () => {
        keys.ends.push(performance.now());
        channel.port1.close();
      };
      channel.port2.postMessage(0);
    });
  };
  addEventListener(
    "keydown",
    (event) => {
      if ((window.noteKeys.kind === "latin" || window.noteKeys.kind === "표의 칸") && event.key.length === 1)
        started(event.timeStamp);
    },
    true,
  );
  addEventListener(
    "beforeinput",
    (event) => {
      if (window.noteKeys.kind === "hangul" && event.inputType === "insertCompositionText") started(event.timeStamp);
    },
    true,
  );
}

/**
 * The time of the one key just typed. A jamo that moves on commits first, which is an event of its own, so it
 * runs from the first event to the last screen.
 */
async function sample(page: Page) {
  await page.waitForFunction(
    () => window.noteKeys.starts.length > 0 && window.noteKeys.ends.length === window.noteKeys.starts.length,
    undefined,
    { timeout: WAIT_MS },
  );
  const time = await page.evaluate(() => {
    const { starts, ends } = window.noteKeys;
    const time = (ends.at(-1) as number) - (starts[0] as number);
    starts.length = 0;
    ends.length = 0;
    return time;
  });
  if (!(time > 0)) throw new Error(`Bad key time: ${time}`);
  return time;
}

/** The typed text's length and what stands at `at`, read from the app's own editor. */
const written = (page: Page, at: number, length: number) =>
  page.evaluate(
    async ({ at, length }) => {
      const path = "/src/features/documents/editorStates.ts";
      const { activeEditors } = (await import(path)) as { activeEditors: Map<string, EditorView> };
      const [view] = activeEditors.values();
      if (!view) throw new Error("No editor is on screen");
      return { size: view.state.doc.length, text: view.state.sliceDoc(at, at + length) };
    },
    { at, length },
  );

/** Puts the cursor at the typing place and waits until the screen has not changed for a second. */
async function settle(page: Page, at: number) {
  await page.evaluate(async (at) => {
    const path = "/src/features/documents/editorStates.ts";
    const { activeEditors } = (await import(path)) as { activeEditors: Map<string, EditorView> };
    const [view] = activeEditors.values();
    if (!view) throw new Error("No editor is on screen");
    view.focus();
    view.dispatch({ selection: { anchor: at }, scrollIntoView: true });
  }, at);
  await page.evaluate(
    () =>
      new Promise<void>((resolve, reject) => {
        const quiet = () => {
          observer.disconnect();
          clearTimeout(limit);
          resolve();
        };
        let timer = setTimeout(quiet, 1000);
        const observer = new MutationObserver(() => {
          clearTimeout(timer);
          timer = setTimeout(quiet, 1000);
        });
        const limit = setTimeout(() => {
          observer.disconnect();
          clearTimeout(timer);
          reject(new Error("The screen did not become quiet"));
        }, 60_000);
        observer.observe(document, { childList: true, characterData: true, attributes: true, subtree: true });
      }),
  );
}

const middle = (values: number[]) => (values.length ? percentile(values, 0.5) : null);

test("time from a key to the screen that shows it, in a note", async ({ page, stack }, info) => {
  test.setTimeout(40 * 60_000);
  const vault = join(stack.home, "notes");
  mkdirSync(join(vault, dirname(PICTURE)), { recursive: true });
  writeFileSync(
    join(vault, PICTURE),
    Buffer.from(
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGD4DwABBAEAX+XDSwAAAABJRU5ErkJggg==",
      "base64",
    ),
  );
  await page.addInitScript(watchKeys);
  const cdp = await page.context().newCDPSession(page);
  const ime = new Ime(page, cdp);
  const latin = "abcdefghij";
  let typedLatin = 0;

  /** Types `count` keys of a kind and returns their times and the text they made. */
  const keys = async (kind: Kind, count: number) => {
    const times: number[] = [];
    let text = "";
    await page.evaluate((kind) => {
      window.noteKeys = { kind, starts: [], ends: [] };
    }, kind);
    if (kind !== "hangul") {
      for (let n = 0; n < count; n++) {
        const key = latin[typedLatin++ % latin.length] as string;
        await page.keyboard.press(key);
        times.push(await sample(page));
        text += key;
      }
    } else {
      // Three jamo make each syllable; the composition is committed after the last one.
      text = "한".repeat(Math.ceil(count / 3));
      await ime.type(text, {
        onStep: async () => {
          const time = await sample(page);
          if (times.length < count) times.push(time);
        },
      });
    }
    await page.evaluate(() => {
      window.noteKeys = { starts: [], ends: [] };
    });
    if (times.length !== count) throw new Error(`${times.length} samples for ${count} ${kind} keys`);
    return { times, text };
  };

  const results = [];
  let views: (string | null)[] = process.env.DEVBOX_MEASURE_CELLS ? ["원문", "편집"] : [null];
  for (const [index, bytes] of SIZES.entries()) {
    const ordinary = bigNote(bytes);
    for (let view = 0; view < views.length; view++) {
      for (const kind of KINDS) {
        const cell = kind === "표의 칸";
        if (cell && views[view] !== "편집") continue;
        const onlyCells = process.env.DEVBOX_MEASURE_CELLS;
        if (onlyCells && (!cell || index > 1 || (onlyCells !== "1" && onlyCells !== String(bytes / 1024)))) continue;
        const row = "| 0 ".repeat(10) + "|\n";
        const table = "\n\n" + row + "| - ".repeat(10) + "|\n" + row.repeat(200) + "\n";
        const note = cell ? bigNote(bytes - table.length) + table : ordinary;
        const at = cell ? note.length - 1 - row.length * 101 + 4 * 4 + 3 : typingPlace(note);
        // A file of its own, so that no earlier typing takes from the room under the limit.
        const name = `keys-${index}-${view}-${kind}.md`;
        writeFileSync(join(vault, name), note);
        await page.goto(`/notes?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom&path=${name}`);
        await expect(page.getByText("데몬 연결됨")).toBeVisible();
        const editor = page.getByRole("textbox", { name: "노트 편집기" });
        await expect(editor).toHaveAttribute("aria-readonly", "false", { timeout: 60_000 });
        const group = page.getByRole("group", { name: "노트 보기" });
        if ((await group.count()) > 0) views = ["원문", "편집"];
        const label = views[view] ?? null;
        if (label) {
          const button = group.getByRole("button", { name: label, exact: true });
          await button.click();
          await expect(button).toHaveAttribute("aria-pressed", "true");
        }
        await settle(page, cell ? note.length - table.length : at);
        if (cell) {
          const middle = page.getByRole("textbox", { name: "100행 5열", exact: true });
          await middle.focus();
          await page.keyboard.press("End");
        }

        let typed = "";
        const before = await written(page, at, 0);
        typed += (await keys(kind, WARMUP)).text;
        const sets = [];
        for (let set = 0; set < SETS; set++) {
          const discarded = [];
          for (let attempt = 0; ; attempt++) {
            const started = new Date().toISOString();
            const loadBefore = loadavg()[0] as number;
            const { times, text } = await keys(kind, RUNS);
            const load = [loadBefore, loadavg()[0] as number];
            typed += text;
            const taken = {
              started,
              load,
              p50: percentile(times, 0.5),
              p95: percentile(times, 0.95),
              samples: times,
            };
            const busy = load.some((value) => value >= BUSY);
            if (busy && attempt < RETRIES) {
              discarded.push(taken);
              continue;
            }
            sets.push({ ...taken, ...(busy && { invalid: "무효" }), discarded });
            break;
          }
        }
        // Every key measured reached the note, at the place chosen.
        const after = await written(page, at, typed.length);
        expect(after.text).toBe(typed);
        expect(after.size).toBe(before.size + typed.length);

        const valid = sets.filter((set) => !set.invalid);
        results.push({
          bytes,
          view: label ?? "editor",
          kind,
          // Over the sets measured on a quiet enough machine; null when there was none.
          medianP50: middle(valid.map((set) => set.p50)),
          medianP95: middle(valid.map((set) => set.p95)),
          // Over every set kept, the invalid ones too.
          allSets: { medianP50: middle(sets.map((set) => set.p50)), medianP95: middle(sets.map((set) => set.p95)) },
          invalidSets: sets.length - valid.length,
          sets,
        });
        // Write as it goes: a run that stops late still leaves what it measured.
        await attachJson(info, "note-keys", { runsPerSet: RUNS, warmup: WARMUP, busyLoad: BUSY, results });
      }
    }
  }
});
