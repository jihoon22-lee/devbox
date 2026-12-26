/** The chat screen, measured with the synthetic tool only. */

import { writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import {
  attachJson,
  type Batch,
  beginSet,
  RUNS,
  SETS,
  sampleSets,
  startChat,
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
  /** Already on its way to `drawn`. */
  seen: Set<string>;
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
  const marks: Marks = { received: new Map(), drawn: new Map(), seen: new Set() };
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
        for (const mark of newOnes(decoder.decode(new Uint8Array(data, 9)), (mark) => marks.received.has(mark)))
          marks.received.set(mark, at);
      });
    }
  };
  const draw = (found: string[], node: Node) => {
    if (!found.length) return;
    for (const mark of found) marks.seen.add(mark);
    requestAnimationFrame(() => {
      if (!node.isConnected) return;
      const range = document.createRange();
      range.selectNodeContents(node);
      const box = range.getBoundingClientRect();
      const log = node.parentElement?.closest('[role="log"]')?.getBoundingClientRect();
      if (
        !log ||
        box.height === 0 ||
        box.top >= Math.min(innerHeight, log.bottom) ||
        box.bottom <= Math.max(0, log.top)
      ) {
        for (const mark of found) marks.seen.delete(mark);
        return;
      }
      const at = now();
      for (const mark of found) marks.drawn.set(mark, at);
    });
  };
  new MutationObserver((records) => {
    for (const record of records) {
      const nodes = record.type === "characterData" ? [record.target] : record.addedNodes;
      for (const node of nodes) {
        if (!node.parentElement?.closest('[role="log"]')) continue;
        const text = node.textContent ?? "";
        draw(
          newOnes(text, (mark) => marks.seen.has(mark)),
          node,
        );
        // One complete line per marker. A coalesced update only covers the
        // number of extra rows the visible counter actually acknowledges.
        if (!marks.headRows) continue;
        const caption = node.parentElement.textContent ?? "";
        const match = /처음 ([\d,]+)줄.*?나머지 ([\d,]+)줄/.exec(caption);
        if (!match) continue;
        const count = Number(match[1]!.replaceAll(",", "")) + Number(match[2]!.replaceAll(",", "")) - marks.headRows;
        draw(
          [...marks.received.keys()].filter((mark) => !marks.seen.has(mark) && Number(mark.split(":")[0]) < count),
          node,
        );
      }
    }
  }).observe(document, { childList: true, characterData: true, subtree: true });
}

// The head of "1MiB" leaves room for the pieces: above 1 MiB the daemon cuts the middle out.
const ALL = { "100KiB": 100 * 1024, "1MiB": 1000 * 1024 };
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
      const total: Batch<number | null>[] = [];
      const received: Batch<number | null>[] = [];
      for (let set = 0; set < SETS; set++) {
        const title = `${name}-${set}`;
        const id = await startChat(stack, folder, title, "hello");
        const marked = Array.from({ length: RUNS }, (_, n) => piece(`⟦${n}:$now⟧`));
        const tail = [...lead(bytes), ...marked, ...TRAIL];
        const prefix = head(bytes);
        const first = shape === "table" ? prefix.slice(0, prefix.lastIndexOf("\n") + 1) : prefix;
        writeFileSync(join(folder, `${name}.json`), JSON.stringify({ head: first, tail, every: 20 }));
        await idle(stack, id);
        await show(page, id, title, "echo: hello");
        await page.evaluate(
          (headRows) => {
            window.marks.headRows = headRows;
            for (const times of [window.marks.received, window.marks.drawn, window.marks.seen]) times.clear();
          },
          shape === "table" ? first.split("\n").length - 3 : 0,
        );
        const finish = beginSet();
        await submit(stack, id, `say: ${name}.json`);
        // What does not come is counted below.
        await page
          .waitForFunction((count) => window.marks.drawn.size >= count, RUNS, { timeout: WAIT_MS + tail.length * 20 })
          .catch(() => {});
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
            const value = matches.length === 1 ? matches[0]?.[key] : undefined;
            return value === undefined || Number.isNaN(value) ? null : value;
          });
        total.push(finish(whole("total")));
        received.push(finish(whole("received")));
        // The last marker is on screen before the quiet pieces end, and a running turn is not closed.
        await idle(stack, id, WAIT_MS + tail.length * 20);
        await stack.rpc("agents.close", { id, stopRunning: true });
      }
      const summary = { total: summarize(total), received: summarize(received) };
      await attachJson(info, name, { [name + "-total"]: summary.total, [name + "-received"]: summary.received });
      measured(`${name} total`, summary.total);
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

/**
 * When the card with this marker, the task's row as waiting and one more notification were each
 * first on screen, on the Unix clock. Start it before asking.
 */
const requestShown = (page: Page, number: number, title: string) =>
  page.evaluate(
    ({ number, title, wait }) =>
      new Promise<Record<"card" | "row" | "bell", number | null> & { asked: number | null }>((resolve) => {
        const marked = new RegExp(`⟦${number}:(\\d+)⟧`);
        const unread = () =>
          Number(document.querySelector('button[aria-label^="알림 "]')?.getAttribute("aria-label")?.match(/\d+/)?.[0]);
        const before = unread();
        const times = { card: null, row: null, bell: null } as Record<"card" | "row" | "bell", number | null>;
        const found = new Set<string>();
        const done = () => {
          observer.disconnect();
          clearTimeout(timer);
          const mark = [...window.marks.received.keys()].find((mark) => mark.startsWith(`${number}:`));
          resolve({ ...times, asked: mark ? Number(mark.split(":")[1]) : null });
        };
        const record = (name: keyof typeof times) => {
          found.add(name);
          requestAnimationFrame(() => {
            times[name] = Date.now();
            if (Object.values(times).every((time) => time !== null)) done();
          });
        };
        const holds = (selector: string, test: (text: string) => boolean) =>
          [...document.querySelectorAll(selector)].some((element) => test(element.textContent ?? ""));
        const check = () => {
          if (!found.has("card") && holds("[data-card], [data-request]", (text) => marked.test(text))) record("card");
          const waiting = '[aria-label="목록"] [data-state="waiting"]';
          if (!found.has("row") && holds(waiting, (text) => text.includes(title))) record("row");
          if (!found.has("bell") && unread() > before) record("bell");
        };
        const observer = new MutationObserver(check);
        const timer = setTimeout(done, wait);
        observer.observe(document, { childList: true, characterData: true, attributes: true, subtree: true });
      }),
    { number, title, wait: WAIT_MS },
  );

test("an approval request is shown", async ({ page, stack }, info) => {
  test.setTimeout(30 * 60_000);
  useWords(stack);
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
    const shown = requestShown(page, number, "requests");
    await submit(stack, id, `run: true ⟦${number}:$now⟧`);
    const { asked, ...times } = await shown;
    const { generation } = await stack.rpc("agents.conversation", { id });
    const { items } = await stack.rpc("agents.timeline", { id });
    const card = items.findLast((item) => item.body.kind === "request" && item.body.state.type === "open");
    if (card?.body.kind !== "request" || !card.shown) throw new Error("No open request");
    const answer = { type: "choice" as const, choice: "refuse" as const };
    await stack.rpc("agents.respond", { id, generation, request: card.body.id, shown: card.shown, answer });
    await idle(stack, id);
    await expect(list(page).locator('[data-state="idle"]').filter({ hasText: "requests" })).toBeVisible();
    await readAll();
    const after = (time: number | null) => (time === null || asked === null ? null : time - asked);
    return { card: after(times.card), row: after(times.row), bell: after(times.bell) };
  });
  const of = (name: "card" | "row" | "bell") => summarize(sets, (s) => s[name]);
  const summary = { card: of("card"), row: of("row"), bell: of("bell") };
  await attachJson(
    info,
    "request-shown",
    Object.fromEntries(Object.entries(summary).map(([k, v]) => ["request-shown-" + k, v])),
  );
  for (const [name, part] of Object.entries(summary)) measured(`request-shown ${name}`, part);
});

/**
 * `window.chatTyped` is when the next letter in `box` was painted, on the Unix clock. Awaited before the press: in
 * a busy page a key is handled ahead of a script that was sent before it.
 */
const listenForLetter = (page: Page, box: string) =>
  page.evaluate(
    ({ box, wait }) => {
      window.chatTyped = new Promise((resolve) => {
        const input = document.querySelector(box) as HTMLElement;
        const done = (value: number | null) => {
          clearTimeout(timer);
          input.removeEventListener("input", drawn);
          resolve(value);
        };
        // A frame calls its functions before it lays out and paints: a message sent from one comes after that.
        const drawn = () =>
          requestAnimationFrame(() => {
            const { port1, port2 } = new MessageChannel();
            port1.onmessage = () => done(Date.now());
            port2.postMessage(null);
          });
        input.addEventListener("input", drawn, { once: true });
        const timer = setTimeout(() => done(null), wait);
      });
    },
    { box, wait: WAIT_MS },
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
async function typed(page: Page, box: string, press: () => Promise<unknown>) {
  await listenForLetter(page, box);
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
    const latin = await typed(page, box, () => page.keyboard.press("a"));
    await clear(input);
    // One step of a composition: from "하" to "한". No input method of the system takes part.
    await compose("하");
    const hangul = await typed(page, box, () => compose("한"));
    await ime.send("Input.insertText", { text: "한" });
    await clear(input);
    return { latin, hangul };
  };
  const turns = () => Promise.all(ids.map(async (id) => (await stack.rpc("agents.conversation", { id })).turn?.id));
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
    const finish = beginSet();
    const samples = [];
    for (let run = 0; run < RUNS; run++) samples.push(await measure());
    sets.push(finish(samples));
    const running = await turns();
    // All four were still streaming at the end.
    streamed.push(running.every((turn) => turn !== undefined && turn !== null));
    for (const [at, turn] of running.entries()) {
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
