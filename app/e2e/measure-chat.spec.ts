/** The chat screen, measured with the synthetic tool only. */

import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import budgets from "../acceptance/budgets.json" with { type: "json" };
import {
  attachJson,
  type Batch,
  beginSet,
  RUNS,
  SETS,
  sampleSets,
  startChat,
  streamAnswer,
  summarize,
  useWords,
  WAIT_MS,
  WARMUP,
} from "./measure";
import {
  COMPOSER,
  composer,
  idle,
  list,
  log,
  open,
  openedAfterClick,
  row,
  SHAPES,
  show,
  showIncoming,
  submit,
} from "./measure-chat-fixtures";
import { fillFolder, listenForList } from "./measureList";
import { expect, test } from "./support";

// Compares builds, so it checks no limit and the normal E2E run skips it. Set DEVBOX_MEASURE=1 to run it.
test.skip(process.env.DEVBOX_MEASURE !== "1", "측정할 때만 실행한다");

/**
 * Empty pieces, 20 ms each, so that neither the head nor the closing of the answer is in a sample. A head of 1 MiB
 * takes much longer than one of 100 KiB until it is on the screen.
 */
const lead = (bytes: number) => Array.from({ length: bytes > 512 * 1024 ? 1500 : 250 }, () => "");
const TRAIL = Array.from({ length: 100 }, () => "");
/** A name of which nothing was measured fails the run; what was measured is attached all the same. */
const measured = (name: string, summary: ReturnType<typeof summarize>) =>
  expect.soft(summary.deferredSets, name).toBe(0);

/** Times of the markers `⟦<number>:<Unix ms of the tool>⟧`, on the Unix clock. */
interface Marks {
  /** The frame of the WebSocket that carried it reached the page. */
  received: Map<string, number>;
  /** The first screen update after it was in the DOM. */
  drawn: Map<string, number>;
  log?: string;
  headRows?: number;
}

declare global {
  interface Window {
    marks: Marks;
    chatPressedAt: number;
    chatTyped: Promise<number | null>;
  }
}

/** Runs in the page before the app does. */
function watchMarks() {
  const marks: Marks = { received: new Map(), drawn: new Map() };
  window.marks = marks;
  window.chatPressedAt = 0;
  addEventListener(
    "click",
    (event) => {
      window.chatPressedAt = event.timeStamp;
    },
    true,
  );
  // Only the observed total uses the tool's Unix clock.
  const now = () => performance.now();
  // From the end, and only as far as the first one that is known: a long text is not read again.
  const newOnes = (text: string, known: (mark: string) => boolean) => {
    const found: string[] = [];
    for (let at = text.lastIndexOf("⟦"); at >= 0; at = at ? text.lastIndexOf("⟦", at - 1) : -1) {
      const mark = /^⟦(\d+:\d+)⟧/.exec(text.slice(at, at + 40))?.[1];
      if (!mark) continue;
      if (known(mark)) break;
      found.push(mark);
    }
    return found;
  };
  const decoder = new TextDecoder();
  window.WebSocket = class extends WebSocket {
    constructor(url: string | URL, protocols?: string | string[]) {
      super(url, protocols);
      this.addEventListener("message", ({ data }) => {
        if (!(data instanceof ArrayBuffer) || data.byteLength <= 9) return;
        const at = now();
        // Behind the header of the frame.
        for (const mark of newOnes(decoder.decode(new Uint8Array(data, 9)), (mark) => marks.received.has(mark))) {
          marks.received.set(mark, at);
          if (!marks.log) continue;
          const selector = marks.log;
          const index = Number(mark.split(":")[0]);
          void window
            .seen(() => {
              const root = document.querySelector(selector);
              if (!root || marks.received.get(mark) !== at) return;
              if (!marks.headRows) return { root, text: "⟦" + mark + "⟧" };
              // Count only received markers acknowledged by the visible table counter.
              const match = /처음 ([\d,]+)줄.*?나머지 ([\d,]+)줄/.exec(root.textContent ?? "");
              if (!match) return;
              const rows = Number(match[1]!.replaceAll(",", "")) + Number(match[2]!.replaceAll(",", ""));
              if (rows > marks.headRows + index) return { root, text: "나머지 " + match[2] + "줄" };
            })
            .then((drawn) => {
              if (drawn !== null && marks.received.get(mark) === at) marks.drawn.set(mark, drawn);
            });
        }
      });
    }
  };
}

const ALL = { "100KiB": 100 * 1024, "1MiB": 1024 * 1024 };
const SIZES = process.env.DEVBOX_MEASURE_SMALL ? { "100KiB": ALL["100KiB"] } : ALL;

test("streamed text reaches the screen", async ({ page, stack }, info) => {
  test.setTimeout(30 * 60_000);
  useWords(stack);
  const folder = join(stack.home, "stream");
  await page.addInitScript(watchMarks);
  await open(page, stack);
  const only = process.env.DEVBOX_MEASURE_SHAPE;
  const names: string[] = [];
  for (const [shape, { head, piece }] of Object.entries(SHAPES)) {
    if (only && shape !== only) continue;
    for (const [size, bytes] of Object.entries(SIZES)) {
      const name = `stream-${shape}-${size}`;
      names.push(name);
      const answers = [];
      const total: Batch<number | null>[] = [];
      const received: Batch<number | null>[] = [];
      for (let set = 0; set < SETS; set++) {
        const title = `${name}-${set}`;
        const id = await startChat(stack, folder, title, "hello");
        const marked = Array.from({ length: RUNS }, (_, n) => piece(`⟦${n}:$now⟧`));
        const prefix = head(Math.min(bytes, 1000 * 1024));
        const first = shape === "table" ? prefix.slice(0, prefix.lastIndexOf("\n") + 1) : prefix;
        // $now expands to 13 decimal digits. Keep the final marker inside the daemon's 1 MiB limit.
        const remaining = bytes - Buffer.byteLength((first + marked.join("")).replaceAll("$now", "0".repeat(13)));
        if (remaining > 0) marked[RUNS - 1] = marked[RUNS - 1]!.replace("⟧", "⟧" + " ".repeat(remaining));
        const tail = [...lead(bytes), ...marked, ...TRAIL];
        writeFileSync(join(folder, `${name}.json`), JSON.stringify({ head: first, tail, every: 20 }));
        await idle(stack, id);
        await showIncoming(page, id, title, "echo: hello");
        await page.evaluate(
          ({ headRows, id }) => {
            window.marks.log = `[data-pane-target="agent:${id}"] [role="log"]`;
            window.marks.headRows = headRows;
            for (const times of [window.marks.received, window.marks.drawn]) times.clear();
          },
          { id, headRows: shape === "table" ? first.split("\n").length - 3 : 0 },
        );
        const finish = beginSet();
        await submit(stack, id, `say: ${name}.json`);
        // What does not come is counted below.
        await page
          .waitForFunction((count) => window.marks.drawn.size >= count, RUNS, { timeout: WAIT_MS + tail.length * 20 })
          .catch(() => {});
        await idle(stack, id, WAIT_MS + tail.length * 20);
        // The synthetic echo after a 1 MiB answer occupies a separate timeline page.
        const { items } = await stack.rpc("agents.timeline", { id, limit: 1 });
        const echo = items[0];
        if (echo?.body.kind !== "answer" || echo.body.text !== `echo: say: ${name}.json`)
          throw Error("Missing final echo");
        const [answer] = (await stack.rpc("agents.timeline", { id, before: echo.position, limit: 1 })).items;
        const text =
          answer?.body.kind === "answer" && !answer.open && answer.turn === echo.turn ? answer.body.text : "";
        const evidence = streamAnswer(text, first + marked.join(""), RUNS);
        answers.push(evidence);
        const samples = await page.evaluate(() =>
          [...window.marks.drawn].map(([mark, drawn]) => ({
            index: Number(mark.split(":")[0]),
            total: performance.timeOrigin + drawn - Number(mark.split(":")[1]),
            received: drawn - (window.marks.received.get(mark) ?? Number.NaN),
          })),
        );
        const whole = (key: "total" | "received") =>
          Array.from({ length: RUNS }, (_, n) => {
            const matches = samples.filter((s) => s.index === n);
            const value =
              evidence.valid && evidence.bytes >= bytes && matches.length === 1 ? matches[0]?.[key] : undefined;
            return value === undefined || !Number.isFinite(value) || value < 0 ? null : value;
          });
        total.push(finish(whole("total")));
        received.push(finish(whole("received")));
        await stack.rpc("agents.close", { id, stopRunning: true });
      }
      const summary = { total: summarize(total), received: summarize(received) };
      await attachJson(
        info,
        name,
        { [name + "-total"]: summary.total, [name + "-received"]: summary.received },
        { answers },
      );
      measured(`${name} received`, summary.received);
    }
  }
  expect(names).toHaveLength((only ? 1 : 5) * Object.keys(SIZES).length);
});

test("a conversation of 10,000 items opens", async ({ page, stack }, info) => {
  test.setTimeout(40 * 60_000);
  useWords(stack);
  const anchor = await startChat(stack, join(stack.home, "anchor"), "anchor", "hello");
  const big = await startChat(stack, join(stack.home, "big"), "big", "many: 10000");
  await idle(stack, anchor);
  await idle(stack, big, 10 * 60_000);
  await page.addInitScript(watchMarks);
  await open(page, stack);
  const last = "echo: many: 10000";
  await show(page, big, "big", last);
  const sets = await sampleSets(async () => {
    await show(page, anchor, "anchor", "echo: hello");
    await expect(log(page, big)).toHaveCount(0);
    const [time] = await Promise.all([openedAfterClick(page, big, last), row(page, "big").click()]);
    return time;
  });
  const summary = summarize(sets);
  await attachJson(info, "open-10000", summary);
  measured("open-10000", summary);
});

/** Observe the list and the unread count from a cleared bell, before triggering either event. */
const stateShown = (page: Page, title: string, number: number | null) =>
  page.evaluate(
    async ({ number, title, wait }) => {
      const bellButton = () => document.querySelector('button[aria-label^="알림 "]');
      const unread = () => Number(bellButton()?.getAttribute("aria-label")?.match(/\d+/)?.[0]);
      const state = number === null ? "idle" : "waiting";
      const marked = new RegExp(`⟦${number}:\\d+⟧`);
      const [card, row, bell] = await Promise.all([
        number === null
          ? null
          : window.seen(() => {
              for (const root of document.querySelectorAll("[data-card], [data-request]")) {
                const text = root.textContent?.match(marked)?.[0];
                if (text) return { root, text };
              }
            }, wait),
        window.seen(() => {
          const rows = document.querySelectorAll('[aria-label="목록"] [data-state="' + state + '"]');
          return { root: [...rows].find((r) => r.textContent?.includes(title)) ?? null, text: title };
        }, wait),
        window.seen(() => (unread() === 1 ? { root: bellButton() } : undefined), wait),
      ]);
      const mark = [...window.marks.received.keys()].find((mark) => mark.startsWith(`${number}:`));
      const unix = (at: number | null) => (at === null ? null : performance.timeOrigin + at);
      return { card: unix(card), row: unix(row), bell: unix(bell), asked: mark ? Number(mark.split(":")[1]) : null };
    },
    { number, title, wait: WAIT_MS },
  );

test("an approval request is shown", async ({ page, stack }, info) => {
  test.setTimeout(30 * 60_000);
  writeFileSync(stack.chatScript, JSON.stringify([{ on: "words", timeTurns: true }]));
  const id = await startChat(stack, join(stack.home, "requests"), "requests", "hello");
  await idle(stack, id);
  await page.addInitScript(watchMarks);
  await open(page, stack);
  await show(page, id, "requests", "echo: hello");
  const bell = page.getByRole("button", { name: /^알림 \d+개$/ });
  // A task has one notification, so the count only moves from a read one.
  const readAll = async () => {
    await bell.click();
    await page.getByRole("button", { name: "모두 읽음", exact: true }).click();
    await page.getByRole("button", { name: "알림 센터 닫기", exact: true }).click();
    await expect(bell).toHaveAccessibleName("알림 0개");
  };
  await readAll();
  let number = 0;
  const sets = await sampleSets(async () => {
    number++;
    const shown = stateShown(page, "requests", number);
    await submit(stack, id, `run: true ⟦${number}:$now⟧`);
    const { asked, ...times } = await shown;
    const { generation } = await stack.rpc("agents.conversation", { id });
    const { items } = await stack.rpc("agents.timeline", { id });
    const card = items.findLast((item) => item.body.kind === "request" && item.body.state.type === "open");
    if (card?.body.kind !== "request" || !card.shown) throw new Error("No open request");
    const answer = { type: "choice" as const, choice: "refuse" as const };
    await readAll();
    const done = stateShown(page, "requests", null);
    await stack.rpc("agents.respond", { id, generation, request: card.body.id, shown: card.shown, answer });
    const completed = await done;
    await idle(stack, id);
    const ends = readFileSync(stack.chatScript + ".received.jsonl", "utf8")
      .trimEnd()
      .split("\n")
      .map((line) => JSON.parse(line))
      .filter((entry) => entry.ended === card.turn);
    const ended: number | null = ends.length === 1 ? ends[0].ms : null;
    await readAll();
    const after = (time: number | null, start: number | null) =>
      time === null || start === null || time < start ? null : time - start;
    return {
      card: after(times.card, asked),
      row: after(times.row, asked),
      bell: after(times.bell, asked),
      doneRow: after(completed.row, ended),
      doneBell: after(completed.bell, ended),
    };
  });
  // Completion uses the first 20 turns of each set. Short fixture runs stay short.
  const completion = sets.map((set) => ({
    ...set,
    samples: set.samples.slice(0, budgets.runsByName["done-shown-row"]),
  }));
  const summary = {
    "request-shown-card": summarize(sets, (s) => s.card),
    "request-shown-row": summarize(sets, (s) => s.row),
    "request-shown-bell": summarize(sets, (s) => s.bell),
    "done-shown-row": summarize(completion, (s) => s.doneRow),
    "done-shown-bell": summarize(completion, (s) => s.doneBell),
  };
  await attachJson(info, "request-shown", summary);
  // A missing completion timestamp is local to that surface. A failed
  // browser outcome would instead invalidate every approval in this run.
  for (const [name, part] of Object.entries(summary)) {
    if (name.startsWith("request-shown-")) measured(name, part);
  }
});

/**
 * `window.chatTyped` is when the next letter in `box` was painted, on the Unix clock. Awaited before the press: in
 * a busy page a key is handled ahead of a script that was sent before it.
 */
const listenForLetter = (page: Page, box: string, text: string) =>
  page.evaluate(
    ({ box, text, wait }) => {
      const input = document.querySelector<HTMLElement>(box);
      window.chatTyped = window
        .seen(() => {
          const root = input?.querySelector(".cm-line");
          if (!input?.isContentEditable || !input.contains(document.activeElement) || root?.textContent !== text)
            return;
          return { root, text, control: input };
        }, wait)
        .then((at) => (at === null ? null : performance.timeOrigin + at));
    },
    { box, text, wait: WAIT_MS },
  );

/** The composer is a text box without a value: only an empty one shows what can be written. */
async function clear(input: Locator) {
  await input.press("Control+A");
  await input.press("Backspace");
  await expect(input.locator(".cm-placeholder")).toBeVisible();
}

/**
 * From the press itself, not from the time its event names: an event of a composition is made only once the page
 * has time for it, and the wait before that is what a user feels.
 */
async function typed(page: Page, box: string, text: string, press: () => Promise<unknown>) {
  await listenForLetter(page, box, text);
  const pressed = Date.now();
  await press();
  const painted = await page.evaluate(() => window.chatTyped);
  return painted === null ? null : painted - pressed;
}

test("typing while four answers stream", async ({ page, stack }, info) => {
  test.setTimeout(30 * 60_000);
  useWords(stack);
  const names = ["four-1", "four-2", "four-3", "four-4"] as const;
  const ids: string[] = [];
  for (const name of names) ids.push(await startChat(stack, join(stack.home, name), name, "hello"));
  // Has to outlast a set, 20 s for each sample of a busy PC; it is interrupted after one.
  const tail = Array.from({ length: Math.max(6000, (WARMUP + RUNS) * 400) }, (_, n) => `다음 글 ${n} `);
  const mixed = SHAPES.mixed!;
  const head = mixed.head(100 * 1024);
  for (const id of ids) await idle(stack, id);
  await page.addInitScript(watchMarks);
  await open(page, stack);
  const [first, second, third, fourth] = ids as [string, string, string, string];
  await show(page, first, names[0], "echo: hello");
  const beside = async (name: string, id: string, where: string) => {
    await list(page)
      .getByRole("button", { name: `${name} 메뉴` })
      .click();
    await page.getByRole("menuitem", { name: where, exact: true }).click();
    await expect(composer(page, id)).toBeVisible();
  };
  await beside(names[1], second, "현재 칸 오른쪽으로");
  await beside(names[2], third, "현재 칸 아래로");
  await composer(page, first).click();
  await beside(names[3], fourth, "현재 칸 아래로");

  const box = `[data-pane-target="agent:${first}"] ${COMPOSER}`;
  const input = composer(page, first);
  const ime = await page.context().newCDPSession(page);
  const compose = (text: string) =>
    ime.send("Input.imeSetComposition", { text, selectionStart: text.length, selectionEnd: text.length });
  const measure = async () => {
    await input.focus();
    const latin = await typed(page, box, "a", () => page.keyboard.press("a"));
    await clear(input);
    // One step of a composition: from "하" to "한". No input method of the system takes part.
    await compose("하");
    const hangul = await typed(page, box, "한", () => compose("한"));
    await ime.send("Input.insertText", { text: "한" });
    await clear(input);
    return { latin, hangul };
  };
  const turns = () =>
    Promise.all(
      ids.map(async (id) => {
        const turn = (await stack.rpc("agents.conversation", { id })).turn?.id;
        const { items } = await stack.rpc("agents.timeline", { id });
        const answer = items.findLast((item) => item.turn === turn && item.open && item.body.kind === "answer");
        return { turn, length: answer?.body.kind === "answer" ? answer.body.text.length : 0 };
      }),
    );
  const sets: Batch<Awaited<ReturnType<typeof measure>>>[] = [];
  const streamed: boolean[] = [];
  for (let set = 0; set < SETS; set++) {
    // Only this set says it, and only once its head has all arrived.
    const begun = `묶음 ${set} 시작 `;
    // In a paragraph of its own: the head ends within a table, and a line of a table is not shown before its end.
    const script = JSON.stringify({ head, tail: [mixed.piece(begun), ...tail], every: 50 });
    for (const name of names) writeFileSync(join(stack.home, name, "say.json"), script);
    for (const id of ids) await submit(stack, id, "say: say.json");
    for (const id of ids) await expect(log(page, id)).toContainText(begun, { timeout: WAIT_MS });
    if (set === 0) for (let run = 0; run < WARMUP; run++) await measure();
    const before = await turns();
    const finish = beginSet();
    const samples = [];
    for (let run = 0; run < RUNS; run++) samples.push(await measure());
    sets.push(finish(samples));
    const running = await turns();
    streamed.push(
      running.every(
        ({ turn, length }, i) =>
          !!turn && turn === before[i]?.turn && before[i]!.length > 0 && length > before[i]!.length,
      ),
    );
    for (const [at, { turn }] of running.entries()) {
      const id = ids[at] as string;
      const { generation } = await stack.rpc("agents.conversation", { id });
      if (turn) await stack.rpc("agents.interrupt", { id, generation, what: { type: "turn", turn } });
      await idle(stack, id);
    }
  }
  // A set in which an answer ended early was measured with less going on.
  const of = (name: "latin" | "hangul") =>
    summarize(
      sets.map((batch, i) => ({ ...batch, samples: batch.samples.map((s) => (streamed[i] ? s[name] : null)) })),
    );
  const summary = { latin: of("latin"), hangul: of("hangul") };
  await attachJson(
    info,
    "type-while-4-stream",
    { "type-while-4-stream-latin": summary.latin, "type-while-4-stream-hangul": summary.hangul },
    { streamed },
  );
  for (const [name, part] of Object.entries(summary)) measured(`type-while-4-stream ${name}`, part);
});

test("the commands of a tool are listed", async ({ page, stack }, info) => {
  test.setTimeout(30 * 60_000);
  const commands = Array.from({ length: 500 }, (_, n) => ({ name: `command-${n}`, description: `What ${n} does` }));
  writeFileSync(stack.chatScript, JSON.stringify([{ on: "words", commands }]));
  const id = await startChat(stack, join(stack.home, "commands"), "commands", "hello");
  await idle(stack, id);
  await page.addInitScript(watchMarks);
  await open(page, stack);
  await show(page, id, "commands", "echo: hello");
  const input = composer(page, id);
  await input.focus();
  const sets = await sampleSets(async () => {
    await listenForList(page, "/", "/");
    await page.keyboard.press("/");
    const time = await page.evaluate(() => window.chatTyped);
    await clear(input);
    await expect(page.locator(".cm-tooltip")).toHaveCount(0);
    return time;
  });
  const summary = summarize(sets);
  await attachJson(info, "suggest-commands", summary);
  measured("suggest-commands", summary);
});

test("files are found with each letter", async ({ page, stack }, info) => {
  test.setTimeout(30 * 60_000);
  useWords(stack);
  const names = ["files-1", "files-2"] as const;
  const ids: string[] = [];
  for (const name of names) {
    fillFolder(join(stack.home, name));
    ids.push(await startChat(stack, join(stack.home, name), name, "hello"));
  }
  for (const id of ids) await idle(stack, id);
  await page.addInitScript(watchMarks);
  await open(page, stack);
  const few = page.getByText("파일이 많아 일부만 찾음", { exact: true });
  const list = page.locator(".cm-tooltip");
  /** From a press to the candidates it brings. */
  const pressed = async (key: string, first: string) => {
    await listenForList(page, key, first);
    await page.keyboard.press(key);
    return page.evaluate(() => window.chatTyped);
  };
  const at = async (which: 0 | 1) => {
    await show(page, ids[which]!, names[which], "echo: hello");
    const input = composer(page, ids[which]!);
    await input.focus();
    return input;
  };

  // The daemon keeps the list of the folder that was searched last, so that each of these walks through one.
  const finish = beginSet();
  let truncated = 0;
  const first: (number | null)[] = [];
  for (let run = 0; run < Math.min(10, RUNS); run++) {
    const input = await at(run % 2 ? 1 : 0);
    first.push(await pressed("@", "part-"));
    truncated += await few.count();
    await clear(input);
    await expect(list).toHaveCount(0);
  }
  const walks = summarize([finish(first)]);
  await attachJson(info, "suggest-files-first", walks, { truncated });
  measured("suggest-files-first", walks);

  const input = await at(0);
  const sets = await sampleSets(async () => {
    await pressed("@", "part-");
    const time = await pressed("q", "quick-");
    await clear(input);
    await expect(list).toHaveCount(0);
    return time;
  });
  const letters = summarize(sets);
  await attachJson(info, "suggest-files", letters);
  measured("suggest-files", letters);
});
