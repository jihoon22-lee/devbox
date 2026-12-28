import { activeEditors } from "./draftInput";
import { DRAFT_KEY, stored } from "./draftStorage";
import {
  appendQuote,
  composingDrafts,
  draftOf,
  dropDrafts,
  finishEditorInput,
  putLast,
  sharedDraft,
  stampOf,
  useDrafts,
} from "./drafts";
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

test.each(["앞 ", "/review "])(
  "matching compositions adopt the durable version of %s after a skipped event",
  async (prefix) => {
    const command = { name: "review", origin: "typed" } as const;
    const plain = { origin: "outside" } as const;
    const here = useDrafts.getState();
    here.write(id, prefix, prefix.startsWith("/") ? command : plain);
    const input = { text: prefix, stamp: stampOf(id), editor: true, saved: true };
    const there = await peer();
    const previous = localStorage.getItem(DRAFT_KEY);
    activeEditors.set(id, input);
    composingDrafts.add(id);
    // The other window stores the same last syllable before ours gets the lock.
    there.write(id, prefix + "한", plain);
    const committed = localStorage.getItem(DRAFT_KEY);
    window.dispatchEvent(new StorageEvent("storage", { key: DRAFT_KEY, oldValue: previous, newValue: committed }));
    here.write(id, prefix + "ㅎ", plain, input);
    here.write(id, prefix + "한", prefix.startsWith("/") ? command : plain, input);
    expect(stampOf(id)).not.toBe(held().stamps?.[id]);
    finishEditorInput(id, input);
    await navigator.locks.request(DRAFT_KEY, () => {});
    expect(sharedDraft(id)).toBe("same");
    expect(stampOf(id)).toBe(held().stamps?.[id]);
    expect(draftOf(id)).toMatchObject({ text: prefix + "한", command: undefined });
    expect(useDrafts.getState().marks[id]).toEqual(plain);
    expect(localStorage.getItem(DRAFT_KEY)).toBe(committed);
  },
);

test.each(["return", "quote", "typed suffix", "peer suffix", "cleared"])(
  "a locked %s cannot paste an unseen peer's revision into the instruction",
  async (mode) => {
    const peerWords = mode === "peer suffix" ? changed + " 추가" : returned;
    const local = mode === "typed suffix" ? peerWords + " 추가" : mode === "cleared" ? "" : changed;
    const other = await peer();
    const extra = "붙일 내용";
    await navigator.locks.request(DRAFT_KEY, () => {
      other.set(id, peerWords);
      if (mode === "quote") void writing(() => appendQuote(id, extra, () => true));
      else putLast(id, extra);
      // The local editor updates synchronously while all three writes wait.
      useDrafts.getState().set(id, local);
    });
    await navigator.locks.request(DRAFT_KEY, () => {});
    const text = local ? local + (mode === "quote" ? "\n" : "\n\n") + extra : extra;
    expect(draftOf(id).text).toBe(text);
    expect(sharedDraft(id)).toBe("same");
    expect((await peer()).text[id]).toBe(text);
    expect(held().copies?.[id]?.map((copy) => copy.text)).toEqual([peerWords]);
  },
);

test.each([true, false])(
  "a cleared empty draft stays a local edit until its write has run (early event %s)",
  async (early) => {
    const here = useDrafts.getState();
    here.set(id, "");
    const other = await peer();
    await navigator.locks.request(DRAFT_KEY, () => {
      other.set(id, changed);
      if (early)
        void writing(() =>
          window.dispatchEvent(
            new StorageEvent("storage", {
              key: DRAFT_KEY,
              oldValue: null,
              newValue: localStorage.getItem(DRAFT_KEY),
            }),
          ),
        );
      putLast(id, returned);
      here.set(id, "하");
      here.set(id, "");
    });
    await navigator.locks.request(DRAFT_KEY, () => {});
    expect(draftOf(id).text).toBe(returned);
    expect(held().text[id]).toBe(returned);
    expect(held().copies?.[id]).toMatchObject([{ text: changed }]);
  },
);

test("a cancelled syllable with a failed first save still takes the peer's later acknowledgement", async () => {
  const input = { text: first, stamp: stampOf(id), editor: true, saved: true };
  const original = localStorage.getItem(DRAFT_KEY);
  activeEditors.set(id, input);
  composingDrafts.add(id);
  vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new Error("quota");
  });
  const here = useDrafts.getState();
  here.write(id, first + "ㅎ", { origin: "typed" }, input);
  here.write(id, first, { origin: "typed" }, input);
  finishEditorInput(id, input);
  await navigator.locks.request(DRAFT_KEY, () => {});
  expect(held().stamps?.[id]).toBe(input.stamp);
  const empty = JSON.stringify({ state: { text: {}, marks: {}, stamps: {} }, version: 0 });
  localStorage.setItem(DRAFT_KEY, empty);
  window.dispatchEvent(new StorageEvent("storage", { key: DRAFT_KEY, oldValue: original, newValue: empty }));
  expect(draftOf(id).text).toBe("");
  putLast(id, returned);
  await navigator.locks.request(DRAFT_KEY, () => {});
  expect(held().text[id]).toBe(returned);
});

test("a later edit after reading the other window needs no recovery entry", async () => {
  putLast(id, returned);
  const b = await peer();
  b.set(id, changed);
  expect(held().text[id]).toBe(changed);
  expect(held().copies?.[id]).toBeUndefined();
});

test.each([false, true])("a log during composition follows the local command choice (%s)", async (command) => {
  const plain = { origin: "outside" } as const;
  const marked = { origin: "typed", name: "review" } as const;
  const here = useDrafts.getState();
  here.write(id, "/review ", command ? marked : plain);
  const input = { text: "/review ", stamp: stampOf(id), editor: true, saved: true };
  activeEditors.set(id, input);
  composingDrafts.add(id);
  here.write(id, "/review 한", command ? marked : plain, input);
  const other = await peer();
  other.write(id, "/review 다른", command ? plain : marked);
  here.appendOnce(id, "로그");
  finishEditorInput(id, input);
  await navigator.locks.request(DRAFT_KEY, () => {});
  expect(held().text[id]).toBe("/review 한\n로그");
  expect(held().copies?.[id]).toMatchObject([{ text: "/review 다른" }]);
  expect(held().marks[id]).toEqual(command ? marked : plain);
  expect(draftOf(id).command).toBe(command ? "review" : undefined);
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
