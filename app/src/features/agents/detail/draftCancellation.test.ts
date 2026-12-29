import { DRAFT_KEY, stored } from "./draftStorage";

const id = "selection";
const original = "선택한 긴 원문".repeat(40);
const saved = () => stored()!;

// Independent editor and submission state. The storage notifications are still pending.
async function openEditor() {
  vi.resetModules();
  const drafts = await import("./drafts");
  const { activeEditors } = await import("./draftInput");
  const { useDraftCopies } = await import("./draftCopies");
  const { writing } = await import("./writing");
  const text = () => drafts.draftOf(id).text;
  const stamp = () => drafts.stampOf(id);
  return {
    text,
    stamp,
    set: (value: string) => drafts.useDrafts.getState().set(id, value),
    appendQuote: (value: string) => writing(() => drafts.appendQuote(id, value, () => true)),
    putLast: (value: string) => drafts.putLast(id, value),
    copies: () => useDraftCopies.getState().copies[id],
    failed: () => useDraftCopies.getState().failed[id],
    accept: (sent: { version: number; stamp?: string }) =>
      writing(() => drafts.takeSent(id, original, sent.version, sent.stamp)),
    begin() {
      const input = { text: text(), stamp: stamp(), editor: true, saved: drafts.sharedDraft(id) === "same" };
      activeEditors.set(id, input);
      drafts.composingDrafts.add(id);
      return {
        version: drafts.draftOf(id).version,
        stamp: input.stamp,
        write: (value: string) => drafts.useDrafts.getState().write(id, value, { origin: "typed" }, input),
        async finish() {
          drafts.finishEditorInput(id, input);
          await navigator.locks.request(DRAFT_KEY, () => {});
        },
      };
    },
  };
}

beforeEach(() => localStorage.clear());

test.each(["cancel", "keep", "accepted", "late", "suffix"])(
  "cancelling a selection under a nested editor keeps only the displaced unsent original (%s)",
  async (kind) => {
    const b = await openEditor();
    b.set(original);
    const first = b.begin();
    const middle = kind === "suffix" ? original + "ㅎ" : "ㅎ";
    first.write(middle);
    const a = await openEditor();
    const second = a.begin();
    const next = middle + "ㄴ";
    second.write(next);
    const observer = await openEditor();
    if (kind === "accepted") expect(await observer.accept(first)).toBe(true);
    first.write(original);
    await first.finish();
    expect(saved().text[id]).toBe(next);
    if (kind === "late") expect(await observer.accept(first)).toBe(true);
    if (kind !== "keep") second.write(middle);
    await second.finish();
    expect(saved().text[id]).toBe(kind === "keep" ? next : middle);
    expect(saved().inputs?.[id]).toBeUndefined();
    const copies = kind === "keep" || kind === "cancel" ? [original] : [];
    expect(saved().copies?.[id]?.map((entry) => entry.text) ?? []).toEqual(copies);
    expect((await openEditor()).copies()?.map((entry) => entry.text) ?? []).toEqual(copies);
    if (kind === "cancel") expect(b.copies()).toMatchObject([{ text: original }]);
  },
);

test.each(["once", "full"])("an unstamped selection survives a failed cancellation write (%s)", async (kind) => {
  localStorage.setItem(DRAFT_KEY, JSON.stringify({ state: { text: { [id]: original } }, version: 0 }));
  const b = await openEditor();
  const first = b.begin();
  expect(first.stamp).toBeUndefined();
  first.write("ㅎ");
  const set = Storage.prototype.setItem;
  let failed = false;
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
    if (key === DRAFT_KEY && (!failed || kind === "full") && value.includes(original)) {
      failed = true;
      throw new DOMException("quota", "QuotaExceededError");
    }
    set.call(this, key, value);
  });
  first.write(original);
  await first.finish();
  expect(failed).toBe(true);
  expect(b.text()).toBe(original);
  if (kind === "full") expect(b.failed()).toBe(true);
  else {
    expect(saved().text[id]).toBe(original);
    expect(saved().stamps?.[id]).toBe(b.stamp());
    expect(saved().inputs?.[id]).toBeUndefined();
    expect(b.failed()).toBeFalsy();
  }
});

test("a new writer on a restored revision keeps its real parent but skips the idle intermediate owner", async () => {
  const b = await openEditor();
  b.set(original);
  const first = b.begin();
  first.write("ㅎ");
  const a = await openEditor();
  const second = a.begin();
  second.write("ㅎㄴ");
  second.write("ㅎ");
  const c = await openEditor();
  const third = c.begin();
  third.write("ㅎㄱ");
  const before = localStorage.getItem(DRAFT_KEY);
  await second.finish();
  expect(localStorage.getItem(DRAFT_KEY)).toBe(before);
  third.write("ㅎ");
  await third.finish();
  expect(saved().inputs?.[id]).toBe(first.stamp);
  first.write(original);
  await first.finish();
  expect(saved().text[id]).toBe(original);
  expect(saved().inputs?.[id]).toBeUndefined();
  expect(saved().copies?.[id]).toBeUndefined();
});

test.each(["replace", "shorten", "erase", "legacy", "later"])(
  "a destructive %s keeps the original through a forced reopen before compositionend",
  async (kind) => {
    if (kind === "legacy") localStorage.setItem(DRAFT_KEY, JSON.stringify({ state: { text: { [id]: original } } }));
    const b = await openEditor();
    if (kind !== "legacy") b.set(original);
    const input = b.begin();
    if (kind === "later") {
      input.write(original + "ㅎ");
      expect(saved().copies?.[id]).toBeUndefined();
    }
    const partial = kind === "erase" ? "" : kind === "shorten" ? original.slice(0, -8) + "ㅎ" : "ㅎ";
    const writes = vi.spyOn(Storage.prototype, "setItem");
    input.write(partial);
    expect(writes.mock.calls.filter(([key]) => key === DRAFT_KEY)).toHaveLength(1);
    expect(saved().text[id] ?? "").toBe(partial);
    const reopened = await openEditor();
    expect(reopened.copies()?.map((copy) => copy.text)).toEqual([original]);
    if (input.stamp) expect(reopened.copies()?.[0]?.stamp).toBe(input.stamp);
    input.write(partial + "ㅏ");
    expect(saved().copies?.[id]?.map((copy) => copy.text)).toEqual([original]);
    await input.finish();
    expect(saved().text[id]).toBe(partial + "ㅏ");
    expect(saved().copies?.[id]).toBeUndefined();
    expect((await openEditor()).copies()).toBeUndefined();
  },
);

test.each(["append", "insert", "empty"])("a simple %s never stores a second copy of the original", async (kind) => {
  const b = await openEditor();
  const initial = kind === "empty" ? "" : original;
  b.set(initial);
  const at = kind === "insert" ? 13 : initial.length;
  const input = b.begin();
  for (const letter of ["ㅎ", "한"]) {
    input.write(initial.slice(0, at) + letter + initial.slice(at));
    expect(saved().copies?.[id]).toBeUndefined();
  }
  await input.finish();
  expect(saved().copies?.[id]).toBeUndefined();
});

test("when both texts cannot fit, the original survives until the smaller final letter is committed", async () => {
  const b = await openEditor();
  b.set(original);
  const input = b.begin();
  const set = Storage.prototype.setItem;
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
    if (key === DRAFT_KEY && value.includes(original)) throw new DOMException("quota", "QuotaExceededError");
    set.call(this, key, value);
  });
  input.write("ㅎ");
  expect((await openEditor()).text()).toBe(original);
  input.write("한");
  await input.finish();
  expect(saved().text[id]).toBe("한");
  expect(saved().copies?.[id]).toBeUndefined();
  expect(b.failed()).toBeFalsy();
});

test.each(["own", "peer", "legacy", "retry", "appendQuote", "putLast"])(
  "the first saved edit after persistent quota distinguishes the %s intermediate letter",
  async (kind) => {
    if (kind === "legacy") localStorage.setItem(DRAFT_KEY, JSON.stringify({ state: { text: { [id]: original } } }));
    const b = await openEditor();
    if (kind !== "legacy") b.set(original);
    const input = b.begin();
    input.write("ㅎ");
    const prior = saved().stamps?.[id];
    const set = Storage.prototype.setItem;
    const quota = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
      if (key === DRAFT_KEY && value.includes(original)) throw new DOMException("quota", "QuotaExceededError");
      set.call(this, key, value);
    });
    input.write(original);
    await input.finish();
    expect(b.text()).toBe(original);
    expect(b.failed()).toBe(true);
    if (kind === "retry") {
      b.set(original + "!");
      await navigator.locks.request(DRAFT_KEY, () => {});
      expect(b.text()).toBe(original + "!");
      expect(saved().stamps?.[id]).toBe(prior);
      expect(b.failed()).toBe(true);
    }
    quota.mockRestore();
    const reopened = await openEditor();
    const recovered = reopened.copies()?.map((copy) => copy.text);
    if (kind === "peer") {
      reopened.set("ㅎ");
      expect(saved().stamps?.[id]).not.toBe(prior);
    }
    const suffix = kind === "appendQuote" ? "\n인용" : kind === "putLast" ? "\n\n회수" : kind === "retry" ? "!!" : "!";
    if (kind === "appendQuote") expect(await b.appendQuote("인용")).toBe("added");
    else if (kind === "putLast") b.putLast("회수");
    else b.set(original + suffix);
    await navigator.locks.request(DRAFT_KEY, () => {});
    expect(saved().text[id]).toBe(original + suffix);
    expect(b.failed()).toBeFalsy();
    const copies = saved().copies?.[id]?.map((copy) => copy.text) ?? [];
    if (kind === "peer") expect(copies).toContain("ㅎ");
    else expect(copies).toEqual([]);
    expect(recovered).toEqual([original]);
  },
);

test.each(["accept", "cancel", "commit"])(
  "finishing a replacement by %s leaves an independent copy with the same words intact",
  async (kind) => {
    const b = await openEditor();
    b.set(original);
    const independent = { owner: "separate", text: original, stamp: "other-revision" };
    const state = { ...saved(), copies: { [id]: [independent] } };
    localStorage.setItem(DRAFT_KEY, JSON.stringify({ state, version: 0 }));
    const input = b.begin();
    input.write("ㅎ");
    if (kind === "accept") expect(await (await openEditor()).accept(input)).toBe(true);
    if (kind !== "commit") input.write(original);
    await input.finish();
    const expected = kind === "accept" ? undefined : kind === "cancel" ? original : "ㅎ";
    expect(saved().text[id]).toBe(expected);
    expect(saved().copies?.[id]).toEqual([independent]);
  },
);

test("deleting a task drops its provisional original too", async () => {
  const b = await openEditor();
  b.set(original);
  const input = b.begin();
  input.write("ㅎ");
  expect(saved().copies?.[id]?.map((copy) => copy.text)).toEqual([original]);
  const { dropDrafts } = await import("./drafts");
  dropDrafts(new Set([id]));
  await navigator.locks.request(DRAFT_KEY, () => {});
  expect(saved().text[id]).toBeUndefined();
  expect(saved().inputs?.[id]).toBeUndefined();
  expect(saved().copies?.[id]).toBeUndefined();
});
