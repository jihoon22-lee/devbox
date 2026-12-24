/** Text that comes from outside while a word is composed leaves the word where it is, and is not lost. */
import { type EditorPage, expect, test } from "./editor-page";
import type { NoteEditorPage } from "./pages/note-editor";

type Methods = Omit<NoteEditorPage, "open">;
/** The page's own functions that `EditorPage` does not have. */
function call<M extends keyof Methods>(
  { page }: EditorPage,
  name: M,
  ...args: Parameters<Methods[M]>
): Promise<Awaited<ReturnType<Methods[M]>>> {
  return page.evaluate(
    ([name, args]) =>
      (window as unknown as { noteEditor: Record<string, (...args: unknown[]) => unknown> }).noteEditor[name]?.(
        ...args,
      ),
    [name, args] as [string, unknown[]],
  ) as Promise<Awaited<ReturnType<Methods[M]>>>;
}

type Pairs = Parameters<Methods["rewrite"]>[0];
const word = "하나의";

/** Puts the cursor right behind `둘째 `, `back` characters before the end of that line. */
async function toWord({ page }: EditorPage, back = 0) {
  await page.locator(".cm-line", { hasText: "둘째" }).click();
  await page.keyboard.press("End");
  for (let i = 0; i < back; i++) await page.keyboard.press("ArrowLeft");
}

/** The word stands in its place, and the editor, the screen and the saved text are the same. */
async function check(editor: EditorPage, whole: string, failed = 0) {
  await expect.poll(async () => (await call(editor, "read")).saved).toBe(whole);
  const seen = await call(editor, "read");
  expect(seen).toMatchObject({ text: whole, shown: whole, stored: whole, failed });
  expect(seen.starts).toBeGreaterThan(0);
  expect(seen.ends).toBe(seen.starts);
}

interface Case {
  /** The word that is typed, `하나의` when nothing is said. */
  word?: string;
  /** The note with this word, with or without what came from outside. */
  note(word: string, outside: boolean): string;
  /** How far the word is from the end of its line. */
  back?: number;
  /** What comes from outside, by the number of the jamo it comes after. */
  at: Record<number, Pairs>;
}
const cases: Record<string, Case> = {
  "above and below": {
    note: (word, outside) => (outside ? `첫 문단 위\n\n둘째 ${word}\n\n셋째 아래` : `첫 문단\n\n둘째 ${word}\n\n셋째`),
    at: {
      3: [
        ["첫 문단", "첫 문단 위"],
        ["셋째", "셋째 아래"],
      ],
    },
  },
  "left and right in the line": {
    note: (word, outside) => (outside ? `왼쪽의 글, 둘째 ${word}, 그 오른쪽` : `왼쪽 글, 둘째 ${word}, 오른쪽`),
    back: ", 오른쪽".length,
    at: {
      3: [
        ["왼쪽", "왼쪽의"],
        ["오른쪽", "그 오른쪽"],
      ],
    },
  },
  "right behind the cursor, at the end of the note": {
    note: (word, outside) => `첫 문단\n\n둘째 ${word}${outside ? "\n- 09:05 덧붙인 줄" : ""}`,
    at: { 2: [["", "\n- 09:05 덧붙인 줄"]] },
  },
  "in the word itself": {
    word: "을",
    note: (word, outside) => `둘째 ${outside ? "대화" : "세션"}${word} 닫는다`,
    back: " 닫는다".length,
    at: { 2: [["세션", "대화"]] },
  },
  "in the front matter": {
    note: (word, outside) => `---\ntags: [${outside ? "가, 나" : "가"}]\n---\n\n둘째 ${word}\n`,
    at: { 3: [["[가]", "[가, 나]"]] },
  },
  "three times in one word": {
    note: (word, outside) => (outside ? `첫 1 2 3\n\n둘째 ${word}\n\n끝 1` : `첫\n\n둘째 ${word}\n\n끝`),
    at: {
      2: [["첫", "첫 1"]],
      3: [["첫 1", "첫 1 2"]],
      5: [
        ["첫 1 2", "첫 1 2 3"],
        ["끝", "끝 1"],
      ],
    },
  },
};

/** Undoes step by step. No step takes the word and what came from outside together. */
async function undoApart(editor: EditorPage, { word: whole = word, note }: Case) {
  const words = Array.from({ length: whole.length + 1 }, (_, i) => whole.slice(0, whole.length - i));
  const at = (text: string) => {
    for (const outside of [true, false])
      for (const now of words) if (note(now, outside) === text) return { word: now, outside };
    throw new Error(`Neither the word nor what came from outside: ${text}`);
  };
  let last = at((await call(editor, "read")).text);
  expect(last).toEqual({ word: whole, outside: true });
  while (last.word || last.outside) {
    const now = at(await call(editor, "undoOnce"));
    expect(now).not.toEqual(last);
    expect(now.word === last.word || now.outside === last.outside).toBe(true);
    last = now;
  }
}

async function typeWord(editor: EditorPage, one: Case, layer?: string) {
  await editor.open(one.note("", false), { layer });
  await toWord(editor, one.back);
  await editor.ime.type(one.word ?? word, {
    onStep: async (n) => {
      const pairs = one.at[n];
      if (pairs) await call(editor, "rewrite", pairs);
    },
  });
  await check(editor, one.note(one.word ?? word, true), layer ? 1 : 0);
  await undoApart(editor, one);
}

for (const [name, one] of Object.entries(cases)) {
  test(`a word stays in its place when the note changes ${name}`, ({ editor }) => typeWord(editor, one));
}

// They throw at the jamo after the one the change comes in at.
for (const layer of ["textField", "updateDOM"]) {
  test(`a word stays in its place when ${layer} throws while a change waits`, ({ editor }) =>
    typeWord(editor, cases["above and below"] as Case, layer));
}

test("a change of the disk waits for a word that is open for over a second, and for nothing else", async ({
  editor,
}) => {
  const { note } = cases["above and below"] as Case;
  await editor.open(note("", false));
  await toWord(editor);
  await editor.ime.type("하나", { finish: false });
  // The save goes through while the syllable is open.
  await expect.poll(async () => (await call(editor, "read")).saved).toBe(note("하나", false));
  await editor.outside(note("하나", true));
  await expect.poll(async () => (await call(editor, "read")).stored).toBe(note("하나", true));
  expect(await call(editor, "read")).toMatchObject({ text: note("하나", false), state: "Clean" });
  await editor.ime.commit();
  await expect.poll(async () => (await call(editor, "read")).text).toBe(note("하나", true));
  await editor.ime.type("의");
  await check(editor, note(word, true));
  // One undo takes what was typed last, and nothing that came from outside.
  expect(await call(editor, "undoOnce")).toBe(note("하나", true));

  // With nothing composed it is there at once.
  await call(editor, "rewrite", [["첫 문단 위", "첫 문단"]]);
  expect((await call(editor, "read")).text).toBe(note("하나", true).replace("첫 문단 위", "첫 문단"));
});

for (const [name, leave] of Object.entries({
  "going to another note": "showOther",
  "another window taking the note": "take",
  "closing the pane": "closePane",
} as const)) {
  test(`${name} in the middle of a word keeps the word so far and the change`, async ({ editor }) => {
    const { note, at } = cases["above and below"] as Case;
    await editor.open(note("", false));
    await toWord(editor);
    await editor.ime.type("하나", { finish: false });
    await call(editor, "rewrite", at[3] as Pairs);
    expect((await call(editor, "read")).text).toBe(note("하나", false));
    await call(editor, leave);
    await expect.poll(async () => (await call(editor, "read")).saved).toBe(note("하나", true));
    if (leave !== "take") await call(editor, "showNote");
    // The browser drops the composition with the text, and nothing waits for its end any more.
    await check(editor, note("하나", true));
    const later = note("하나", true).replace("셋째 아래", "셋째 끝");
    if (leave === "take") await editor.outside(later);
    else await call(editor, "rewrite", [["셋째 아래", "셋째 끝"]]);
    await check(editor, later);
    if (leave === "take") return;
    expect(await call(editor, "undoOnce")).toBe(note("하나", true));
    expect(await call(editor, "undoOnce")).toBe(note("하나", false));
    // On a slow machine the undo takes the two syllables one by one.
    expect([note("하", false), note("", false)]).toContain(await call(editor, "undoOnce"));
  });
}
