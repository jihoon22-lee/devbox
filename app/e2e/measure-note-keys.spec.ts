import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { loadavg } from "node:os";
import { dirname, join } from "node:path";

import type { Page } from "@playwright/test";
import { bigNote, PICTURE, typingPlace } from "./big-note";
import { databaseVault } from "./database-vault";
import { hangulSteps } from "./hangul";
import { Ime } from "./ime";
import { attachJson, beginSet, installSeen, RUNS, SETS, sampleSets, summarize, WAIT_MS, WARMUP } from "./measure";
import { expect, test } from "./support";

// Compares builds, so it checks no limit and the normal E2E run skips it. Set DEVBOX_MEASURE=1 to run it.
test.skip(process.env.DEVBOX_MEASURE !== "1", "측정할 때만 실행한다");

// The last one stays 1 KiB under what the app opens for editing.
const SIZES = process.env.DEVBOX_MEASURE_SMALL ? [32 * 1024] : [32 * 1024, 256 * 1024, 2 * 1024 * 1024 - 1024];
const KINDS = ["latin", "hangul", "표의 칸"] as const;
type Kind = (typeof KINDS)[number];

declare global {
  interface Window {
    noteKeys: {
      kind?: Kind | "move";
      expected: string[];
      before: string;
      after: string;
      pending?: Promise<number | null>;
    };
  }
}

/** An IME commit and new composition may belong to the same key. Start on its first event. */
function watchKeys() {
  window.noteKeys = { expected: [], before: "", after: "" };
  const started = (at: number) => {
    const keys = window.noteKeys;
    if (keys.pending || !keys.expected.length) return;
    const edit = keys.expected.shift()!;
    keys.pending = window
      .seen(() => {
        const cell = keys.kind === "표의 칸";
        const control = document.querySelector<HTMLElement>(
          cell ? '[aria-label="100행 5열"]' : '[aria-label="노트 편집기"]',
        );
        if (!control?.isContentEditable || !control.contains(document.activeElement)) return;
        const root = cell ? control : document.getSelection()?.focusNode?.parentElement?.closest(".cm-line");
        if (!root || !control.contains(root)) return;
        if (keys.kind === "move") {
          if (!root.previousElementSibling?.textContent?.includes("513xxx") || !root.textContent?.includes(edit))
            return;
        } else if (root.textContent !== keys.before + edit + keys.after) return;
        if (keys.kind === "move") return { root, control, text: edit };
        return { root, control, text: edit.at(-1), offset: keys.before.length + edit.length - 1 };
      })
      .then((end) => (end === null ? null : end - at));
  };
  addEventListener(
    "keydown",
    (event) => {
      const kind = window.noteKeys.kind;
      if (kind === "move" && event.altKey && event.key === "ArrowDown") started(event.timeStamp);
      if ((kind === "latin" || kind === "표의 칸") && event.key.length === 1) started(event.timeStamp);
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

async function sample(page: Page) {
  return page.evaluate(async () => {
    const keys = window.noteKeys;
    if (!keys.pending) {
      keys.expected.shift();
      return null;
    }
    const elapsed = await keys.pending;
    keys.pending = undefined;
    return elapsed;
  });
}

/** Use the editor's search to bring even a virtualized line into view. */
async function settle(page: Page, find?: string, edge: "ArrowLeft" | "ArrowRight" = "ArrowRight") {
  const editor = page.getByRole("textbox", { name: "노트 편집기" });
  await editor.focus();
  if (find) {
    await page.keyboard.press("Control+Home");
    await page.keyboard.press("Control+f");
    const search = page.locator(".cm-search input").first();
    await search.fill(find);
    // CodeMirror reads the search string on keyup, before Enter uses it.
    await search.press("Shift");
    await search.press("Enter");
    await search.press("Escape");
    await expect(editor).toContainText(find);
    await page.keyboard.press(edge);
  } else {
    await page.keyboard.press("Control+End");
  }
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
  page.setDefaultTimeout(WAIT_MS);
  const vault = join(stack.home, "notes");
  mkdirSync(join(vault, dirname(PICTURE)), { recursive: true });
  writeFileSync(
    join(vault, PICTURE),
    Buffer.from(
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGD4DwABBAEAX+XDSwAAAABJRU5ErkJggg==",
      "base64",
    ),
  );
  await page.addInitScript(installSeen);
  await page.addInitScript(watchKeys);
  const cdp = await page.context().newCDPSession(page);
  const ime = new Ime(page, cdp);
  const latin = "abcdefghij";
  let typedLatin = 0;

  /** Types `count` keys of a kind and returns their times and the text they made. */
  const keys = async (kind: Kind, count: number) => {
    const times: (number | null)[] = [];
    const text =
      kind === "hangul"
        ? "한".repeat(Math.ceil(count / 3))
        : Array.from({ length: count }, () => latin[typedLatin++ % latin.length]).join("");
    let committed = "";
    const expected =
      kind === "hangul"
        ? hangulSteps(text).map((step) => {
            committed += step.commit;
            return committed + step.preview;
          })
        : Array.from(text, (_, i) => text.slice(0, i + 1));
    await page.evaluate(
      ({ kind, expected }) => {
        const selection = document.getSelection()!;
        const range = selection.getRangeAt(0).cloneRange();
        const line =
          kind === "표의 칸"
            ? document.querySelector('[aria-label="100행 5열"]')
            : selection.focusNode?.parentElement?.closest(".cm-line");
        if (!line || !line.contains(range.startContainer)) throw Error("Missing typing position");
        range.setStart(line, 0);
        const at = range.toString().length;
        const content = line.textContent ?? "";
        window.noteKeys = { kind, expected, before: content.slice(0, at), after: content.slice(at) };
      },
      { kind, expected },
    );
    if (kind !== "hangul") {
      for (const key of text) {
        await page.keyboard.press(key);
        times.push(await sample(page));
      }
    } else {
      await ime.type(text, {
        onStep: async () => {
          const time = await sample(page);
          if (times.length < count) times.push(time);
        },
      });
    }
    await page.evaluate(() => {
      window.noteKeys.kind = undefined;
    });
    if (times.length !== count) throw new Error(`${times.length} samples for ${count} ${kind} keys`);
    return { times, text };
  };

  const series = async (kind: Kind, path: string, at: number, name: string, fixture?: object) => {
    const before = readFileSync(path, "utf8");
    let typed = (await keys(kind, WARMUP)).text;
    const sets = [];
    for (let set = 0; set < SETS; set++) {
      const finish = beginSet();
      const { times, text } = await keys(kind, RUNS);
      sets.push(finish(times));
      typed += text;
    }
    const target =
      kind === "표의 칸"
        ? page.getByRole("textbox", { name: "100행 5열", exact: true })
        : page.getByRole("textbox", { name: "노트 편집기" });
    await expect(target).toContainText(typed);
    await page.keyboard.press("Control+s");
    const expected = before.slice(0, at) + typed + before.slice(at);
    await expect.poll(() => readFileSync(path, "utf8") === expected, { timeout: WAIT_MS }).toBe(true);
    await attachJson(info, name, summarize(sets), { fixture });
  };
  let views: (string | null)[] = process.env.DEVBOX_MEASURE_CELLS ? ["원문", "편집"] : [null];
  if (!process.env.DEVBOX_MEASURE_DATABASE && !process.env.DEVBOX_MEASURE_NAVIGATION)
    for (const [index, bytes] of SIZES.entries()) {
      const source = bigNote(bytes);
      const end = typingPlace(source);
      // An unambiguous search hit in both views. Replace exactly seven UTF-8 bytes.
      const marker = "endhere";
      const ordinary = source.slice(0, end - 3) + marker + source.slice(end);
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
          await settle(page, cell ? undefined : marker);
          if (cell) {
            const middle = page.getByRole("textbox", { name: "100행 5열", exact: true });
            await middle.focus();
            await page.keyboard.press("End");
          }

          const id = `note-${bytes / 1024}-${label === "편집" ? "edit" : "source"}-${cell ? "cell" : kind}`;
          await series(kind, join(vault, name), at, id);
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
      await settle(page, "Page body.", "ArrowLeft");
      await expect(grid).toBeInViewport();
      const path = join(vault, data.name);
      await series(
        input,
        path,
        readFileSync(path, "utf8").indexOf("Page body."),
        "note-database-" + input,
        data.fixture,
      );
    }
  }
  if (process.env.DEVBOX_MEASURE_DATABASE || process.env.DEVBOX_MEASURE_SMALL) return;
  const open = async (name: string, text: string, find: string) => {
    writeFileSync(join(vault, name), text);
    await page.goto(`/notes?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom&path=${name}`);
    const editor = page.getByRole("textbox", { name: "노트 편집기" });
    await expect(editor).toHaveAttribute("aria-readonly", "false", { timeout: 60_000 });
    await page.getByRole("group", { name: "노트 보기" }).getByRole("button", { name: "편집", exact: true }).click();
    await settle(page, find);
  };
  for (const bytes of SIZES) {
    const note = bigNote(bytes);
    await open(`views-${bytes}.md`, note, "큰 노트");
    const rounds = await sampleSets(() => cycle(page));
    const name = "note-" + bytes / 1024 + "-view";
    await attachJson(
      info,
      name,
      Object.fromEntries(sequence.map((_, i) => [name + "-" + i, summarize(rounds, (r) => r[i]!)])),
      { sequence },
    );
  }
  const list = Array.from({ length: 1024 }, (_, n) => `- ${String(n).padEnd(55, "x")}\n`);
  const row = 512;
  await open("move.md", list.join(""), "512xxx");
  await page.evaluate(() => {
    window.noteKeys = { kind: "move", expected: ["512xxx"], before: "", after: "" };
  });
  const load = [loadavg()[0]];
  await page.keyboard.press("Alt+ArrowDown");
  const elapsed = await sample(page);
  load.push(loadavg()[0]);
  await page.keyboard.press("Control+s");
  await expect
    .poll(() => readFileSync(join(vault, "move.md"), "utf8").slice(row * 58, row * 58 + 116))
    .toBe(list[row + 1]! + list[row]!);
  const move = { bytes: 58 * 1024, elapsed, load };
  await attachJson(info, "note-move", {}, { move });
  const bytes = 2 * 1024 * 1024;
  const note = bigNote(bytes);
  await open("scroll.md", note, "큰 노트");
  const before = loadavg()[0];
  const scrolled = await scroll(page);
  await attachJson(info, "note-scroll", {}, { scroll: { bytes, load: [before, loadavg()[0]], ...scrolled } });
});
