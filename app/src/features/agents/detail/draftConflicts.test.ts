import { activeEditors } from "./draftInput";
import { DRAFT_KEY, stored } from "./draftStorage";
import { composingDrafts, draftOf, dropDrafts, finishEditorInput, putLast, stampOf, useDrafts } from "./drafts";
import { writing } from "./writing";

const id = "conflict";
const first = "앞부분";
const returned = "회수한 예약";
const changed = "썼던 글 수정";
const held = () => stored()!;

async function peer() {
  vi.resetModules();
  return (await import("./drafts")).useDrafts.getState();
}

beforeEach(async () => {
  localStorage.clear();
  await useDrafts.persist.rehydrate();
  useDrafts.getState().set(id, first);
});

test.each(["queue", "move", "edit"])(
  "a keystroke waiting behind a peer's %s preserves both texts on reload",
  async (mode) => {
    const b = await peer();
    const earlier = mode === "edit" ? returned : first + "\n\n" + returned;
    const { reserveMove } = await import("./drafts");
    const copy = { owner: "backup", text: returned };
    if (mode === "move") expect(reserveMove(id, copy)).toBe(true);
    let aWrote!: Promise<unknown>;
    await navigator.locks.request(DRAFT_KEY, () => {
      aWrote = writing(() => {
        if (mode === "queue") putLast(id, returned);
        if (mode === "move") useDrafts.getState().set(id, earlier, held(), copy);
        if (mode === "edit") useDrafts.getState().set(id, earlier);
      });
      b.set(id, changed.slice(0, 2));
      b.write(id, changed, { origin: "typed" });
    });
    await aWrote;
    await navigator.locks.request(DRAFT_KEY, () => {});
    expect(stored()?.moves?.[id]).toBeUndefined();
    expect((await peer()).text[id]).toBe(changed);
    expect(held().copies?.[id]?.map((copy) => copy.text)).toEqual([earlier]);
    dropDrafts(new Set(["unrelated"]));
    expect(held().copies?.[id]?.map((copy) => copy.text)).toEqual([earlier]);
    dropDrafts(new Set([id]));
    expect(held().copies?.[id]).toBeUndefined();
  },
);

test("a later edit after reading the other window needs no recovery entry", async () => {
  putLast(id, returned);
  const b = await peer();
  b.set(id, changed);
  expect(held().text[id]).toBe(changed);
  expect(held().copies?.[id]).toBeUndefined();
});

test.each([true, false])(
  "an append queued first preserves a newer local command choice (command %s)",
  async (command) => {
    const text = "/review 문서";
    const marked = { origin: "typed", name: "review" } as const;
    const plain = { origin: "outside" } as const;
    useDrafts.getState().write(id, text, command ? plain : marked);
    await navigator.locks.request(DRAFT_KEY, () => {
      putLast(id, returned);
      useDrafts.getState().write(id, text, command ? marked : plain);
    });
    await navigator.locks.request(DRAFT_KEY, () => {});
    expect(held().text[id]).toBe(text + "\n\n" + returned);
    expect(held().marks[id]).toEqual(command ? marked : plain);
    expect(draftOf(id).command).toBe(command ? "review" : undefined);
  },
);

test.each([first, ""])(
  "a peer consumed the last composition of '%s' even before either storage event",
  async (start) => {
    useDrafts.getState().set(id, start);
    const input = { text: start, stamp: stampOf(id), editor: true, saved: true };
    activeEditors.set(id, input);
    composingDrafts.add(id);
    useDrafts.getState().write(id, start + "한", { origin: "typed" }, input);
    const b = await peer();
    const other = await import("./drafts");
    expect(other.takeSent(id, start + "한", other.draftOf(id).version, other.stampOf(id))).toBe(true);
    b.set(id, changed);
    finishEditorInput(id, input);
    await navigator.locks.request(DRAFT_KEY, () => {});
    expect([draftOf(id).text, held().text[id]]).toEqual([changed, changed]);
    expect(held().copies?.[id]).toBeUndefined();
  },
);

test("a fresh cancelled syllable cannot revive the previous confirmed syllable before either event", async () => {
  const firstInput = { text: first, stamp: stampOf(id), editor: true, saved: true };
  activeEditors.set(id, firstInput);
  composingDrafts.add(id);
  useDrafts.getState().write(id, first + "한", { origin: "typed" }, firstInput);
  finishEditorInput(id, firstInput);
  await navigator.locks.request(DRAFT_KEY, () => {});
  expect(held().inputs?.[id]).toBeUndefined();
  const b = await peer();
  const other = await import("./drafts");
  expect(other.takeSent(id, first + "한", other.draftOf(id).version, other.stampOf(id))).toBe(true);
  b.set(id, changed);
  const second = { text: first + "한", stamp: stampOf(id), editor: true, saved: false };
  activeEditors.set(id, second);
  composingDrafts.add(id);
  useDrafts.getState().write(id, second.text + "ㄴ", { origin: "typed" }, second);
  useDrafts.getState().write(id, second.text, { origin: "typed" }, second);
  finishEditorInput(id, second);
  await navigator.locks.request(DRAFT_KEY, () => {});
  expect([draftOf(id).text, held().text[id]]).toEqual([changed, changed]);
  expect(held().copies?.[id]).toBeUndefined();
});
