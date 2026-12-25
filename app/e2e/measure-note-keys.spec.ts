import { mkdirSync, writeFileSync } from "node:fs";
import { loadavg } from "node:os";
import { dirname, join } from "node:path";
import type { EditorView } from "@codemirror/view";
import type { Page } from "@playwright/test";
import { bigNote, PICTURE, typingPlace } from "./big-note";
import { databaseVault } from "./database-vault";
import { Ime } from "./ime";
import { attachJson, percentile, RUNS, SETS, sampleSets, summarize, WAIT_MS, WARMUP } from "./measure";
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
    noteKeys: { kind?: Kind | "move"; starts: number[]; ends: number[] };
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
      if (window.noteKeys.kind === "move" && event.altKey && event.key === "ArrowDown") started(event.timeStamp);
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

const sequence = ["원문", "편집", "읽기", "편집"] as const;

/** The heading and the properties at the top distinguish all three views, even while reading waits for the daemon. */
async function cycle(page: Page) {
  return page.evaluate(async (sequence) => {
    const times: number[] = [];
    for (const name of sequence) {
      const buttons = document.querySelectorAll<HTMLButtonElement>('[aria-label="노트 보기"] button');
      const button = [...buttons].find((button) => button.textContent === name);
      if (!button || button.disabled) throw new Error(`No button for ${name}`);
      let start = 0;
      button.addEventListener(
        "click",
        (event) => {
          start = event.timeStamp;
        },
        { once: true },
      );
      button.click();
      const shown = () => {
        if (button.getAttribute("aria-pressed") !== "true") return false;
        if (name === "읽기") return !!document.querySelector('[aria-label="읽기"] [data-preview] h1');
        return (
          !!document.querySelector(".cm-content")?.clientHeight &&
          !!document.querySelector(".cm-note-properties") === (name === "편집")
        );
      };
      const end = await new Promise<number>((resolve, reject) => {
        const frame = () => {
          if (performance.now() - start > 60_000) return reject(new Error(`View not drawn: ${name}`));
          if (!shown()) return requestAnimationFrame(frame);
          const channel = new MessageChannel();
          channel.port1.onmessage = () => {
            resolve(performance.now());
            channel.port1.close();
          };
          channel.port2.postMessage(0);
        };
        requestAnimationFrame(frame);
      });
      times.push(end - start);
    }
    return times;
  }, sequence);
}

/** Cross the whole scroll range in 120 frames, allowing the editor to correct its height on the way. */
async function scroll(page: Page) {
  return page.evaluate(async () => {
    const box = document.querySelector<HTMLElement>(".cm-scroller")!;
    const frame = () => new Promise<number>((resolve) => requestAnimationFrame(resolve));
    let previous = await frame();
    const intervals: number[] = [];
    for (let i = 1; i <= 150; i++) {
      const end = box.scrollHeight - box.clientHeight;
      if (end <= 0) throw new Error("No scroll range");
      box.scrollTop = end * Math.min(1, i / 120);
      const now = await frame();
      intervals.push(now - previous);
      previous = now;
      if (i > 120 && box.scrollHeight - box.clientHeight - box.scrollTop < 1)
        return { longest: Math.max(...intervals), intervals, height: box.scrollHeight };
    }
    throw new Error("Did not reach the end");
  });
}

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

  const results: object[] = [];
  const viewsMeasured: object[] = [];
  let fixture: ReturnType<typeof databaseVault>["fixture"] | undefined;
  const record = (more = {}) =>
    attachJson(info, "note-keys", {
      runsPerSet: RUNS,
      warmup: WARMUP,
      busyLoad: BUSY,
      results,
      views: viewsMeasured,
      ...(fixture && { environment: "WSL Chromium", fixture }),
      ...more,
    });
  const series = async (kind: Kind, at: number) => {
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
    return {
      kind,
      // Over the sets measured on a quiet enough machine; null when there was none.
      medianP50: middle(valid.map((set) => set.p50)),
      medianP95: middle(valid.map((set) => set.p95)),
      // Over every set kept, the invalid ones too.
      allSets: { medianP50: middle(sets.map((set) => set.p50)), medianP95: middle(sets.map((set) => set.p95)) },
      invalidSets: sets.length - valid.length,
      sets,
    };
  };
  let views: (string | null)[] = process.env.DEVBOX_MEASURE_CELLS ? ["원문", "편집"] : [null];
  if (!process.env.DEVBOX_MEASURE_DATABASE && !process.env.DEVBOX_MEASURE_NAVIGATION)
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

          results.push({ bytes, view: label ?? "editor", ...(await series(kind, at)) });
          // Write as it goes: a run that stops late still leaves what it measured.
          await record();
        }
      }
    }
  if (process.env.DEVBOX_MEASURE_CELLS) return;
  if (!process.env.DEVBOX_MEASURE_NAVIGATION) {
    await page.goto("about:blank");
    await stack.stopDaemon();
    const data = databaseVault(vault, 1000);
    await stack.startDaemon();
    await page.goto(`/notes?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom&path=${data.name}`);
    await page.getByRole("group", { name: "노트 보기" }).getByRole("button", { name: "편집", exact: true }).click();
    await expect(page.getByRole("textbox", { name: "노트 편집기" })).toHaveAttribute("aria-readonly", "false", {
      timeout: WAIT_MS,
    });
    const grid = page.getByRole("grid", { name: "데이터베이스의 표" });
    await expect(grid).toHaveAttribute("aria-rowcount", "1001", { timeout: 60_000 });
    for (const input of ["latin", "hangul"] as const) {
      await settle(page, data.at);
      await expect(grid).toBeInViewport();
      const { kind, ...stats } = await series(input, data.at);
      results.push({
        bytes: 32 * 1024,
        view: "편집",
        kind: "데이터베이스가 있는 페이지",
        input: kind,
        targetP95Ms: 50,
        ...stats,
      });
      fixture = data.fixture;
      await record();
    }
  }
  if (process.env.DEVBOX_MEASURE_DATABASE) return;
  const open = async (name: string, text: string, at: number) => {
    writeFileSync(join(vault, name), text);
    await page.goto(`/notes?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom&path=${name}`);
    const editor = page.getByRole("textbox", { name: "노트 편집기" });
    await expect(editor).toHaveAttribute("aria-readonly", "false", { timeout: 60_000 });
    await page.getByRole("group", { name: "노트 보기" }).getByRole("button", { name: "편집", exact: true }).click();
    await settle(page, at);
  };
  for (const bytes of SIZES) {
    const note = bigNote(bytes);
    await open(`views-${bytes}.md`, note, note.indexOf("큰 노트"));
    const load = loadavg()[0];
    const rounds = await sampleSets(() => cycle(page));
    viewsMeasured.push({
      bytes,
      load: [load, loadavg()[0]],
      changes: sequence.map((to, index) => ({
        from: sequence[index - 1] ?? "편집",
        to,
        ...summarize(rounds.map((set) => set.map((times) => times[index]!))),
      })),
    });
    await record();
  }
  const list = Array.from({ length: 1024 }, (_, n) => `- ${String(n).padEnd(55, "x")}\n`);
  const row = 512;
  await open("move.md", list.join(""), row * 58 + 2);
  await page.evaluate(() => {
    window.noteKeys = { kind: "move", starts: [], ends: [] };
  });
  const load = [loadavg()[0]];
  await page.keyboard.press("Alt+ArrowDown");
  const elapsed = await sample(page);
  load.push(loadavg()[0]);
  expect((await written(page, row * 58, 116)).text).toBe(list[row + 1]! + list[row]!);
  const move = { bytes: 58 * 1024, elapsed, load };
  await record({ move });
  const bytes = 2 * 1024 * 1024;
  const note = bigNote(bytes);
  await open("scroll.md", note, note.indexOf("큰 노트"));
  const before = loadavg()[0];
  const scrolled = await scroll(page);
  await record({ move, scroll: { bytes, load: [before, loadavg()[0]], ...scrolled } });
});
