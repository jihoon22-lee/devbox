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
    accept: (sent: { text: string; version: number; stamp?: string }) =>
      writing(() => drafts.takeSent(id, sent.text, sent.version, sent.stamp)),
    begin() {
      const input = {
        text: text(),
        stamp: stamp(),
        editor: true,
        saved: drafts.sharedDraft(id) === "same",
        interrupted: false,
      };
      activeEditors.set(id, input);
      drafts.composingDrafts.add(id);
      return {
        text: input.text,
        version: drafts.draftOf(id).version,
        stamp: input.stamp,
        write: (value: string) => drafts.useDrafts.getState().write(id, value, { origin: "typed" }, input),
        async finish(interrupted = false) {
          input.interrupted = interrupted;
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

test.each(["keep", "cancel", "accepted", "late"])(
  "an interrupted outer selection leaves the new editor and any unconfirmed original intact (%s)",
  async (kind) => {
    const a = await openEditor();
    a.set(original);
    const outer = a.begin();
    outer.write("ㅎ");
    const b = await openEditor();
    const inner = b.begin();
    inner.write("ㅎㄴ");
    const owner = saved().inputOwners?.[id];
    if (kind === "accepted") expect(await b.accept(outer)).toBe(true);
    await outer.finish(true);
    expect(saved().text[id]).toBe("ㅎㄴ");
    expect(saved().inputOwners?.[id]).toBe(owner);
    expect(saved().inputs?.[id]).toBe(inner.stamp);
    expect(saved().inputParents?.[id]).toBeUndefined();
    if (kind === "cancel") inner.write("ㅎ");
    await inner.finish();
    if (kind === "late") expect(await b.accept(outer)).toBe(true);
    expect(saved().text[id]).toBe(kind === "cancel" ? "ㅎ" : "ㅎㄴ");
    expect(saved().inputs?.[id]).toBeUndefined();
    const expected = kind === "keep" || kind === "cancel" ? [original] : [];
    expect((await openEditor()).copies()?.map((copy) => copy.text) ?? []).toEqual(expected);
  },
);

test.each(["first", "next", "full", "cancel"])(
  "leaving during a failed selection write never commits the replacement (%s)",
  async (kind) => {
    const a = await openEditor();
    a.set(original);
    const input = a.begin();
    if (kind === "next" || kind === "cancel") input.write("ㅎ");
    const set = Storage.prototype.setItem;
    let failed = false;
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
      if (key === DRAFT_KEY && (!failed || (kind === "full" && value.includes(original)))) {
        failed = true;
        throw new DOMException("quota", "QuotaExceededError");
      }
      set.call(this, key, value);
    });
    const letter = kind === "cancel" ? original : "하";
    input.write(letter);
    await input.finish(true);
    expect(failed).toBe(true);
    expect(a.text()).toBe(letter);
    expect(saved().inputs?.[id]).toBeUndefined();
    expect(saved().inputOwners?.[id]).toBeUndefined();
    expect(saved().text[id]).toBe(kind === "full" ? original : letter);
    expect(!!a.failed()).toBe(kind === "full");
    const expected = kind === "first" || kind === "next" ? [original] : [];
    expect((await openEditor()).copies()?.map((copy) => copy.text) ?? []).toEqual(expected);
  },
);

test("leaving after the local acceptance write failed cannot offer sent words for recovery", async () => {
  const a = await openEditor();
  a.set(original);
  const input = a.begin();
  input.write("ㅎ");
  vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new DOMException("quota", "QuotaExceededError");
  });
  expect(await a.accept(input)).toBe(false);
  await input.finish(true);
  expect(saved().text[id]).toBe("ㅎ");
  expect(saved().inputs?.[id]).toBeUndefined();
  expect((await openEditor()).copies()).toBeUndefined();
});

test.each(["replace", "insert", "accepted", "late", "full"])(
  "an interrupted retry protects only what its last letter displaced (%s)",
  async (kind) => {
    const a = await openEditor();
    a.set(original);
    const input = a.begin();
    const before = kind === "insert" ? "ㅎ" : original + "ㅎ";
    const after = kind === "insert" ? original + "하" : "하";
    input.write(before);
    expect(saved().copies?.[id]?.length ?? 0).toBe(kind === "insert" ? 1 : 0);
    const b = await openEditor();
    if (kind === "accepted") expect(await b.accept(input)).toBe(true);
    const set = Storage.prototype.setItem;
    let writes = 0;
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
      if (key === DRAFT_KEY && (++writes === 1 || (kind === "full" && value.includes(original))))
        throw new DOMException("quota", "QuotaExceededError");
      set.call(this, key, value);
    });
    input.write(after);
    await input.finish(true);
    expect(writes).toBe(2);
    expect(a.text()).toBe(after);
    expect(!!a.failed()).toBe(kind === "full");
    expect(saved().text[id]).toBe(kind === "full" ? before : after);
    if (kind !== "full") expect(saved().inputs?.[id]).toBeUndefined();
    if (kind === "late") {
      expect(saved().copies?.[id]?.[0]).toMatchObject({ text: original, stamp: input.stamp });
      expect(await b.accept(input)).toBe(true);
    }
    const expected = kind === "replace" ? [original] : [];
    expect((await openEditor()).copies()?.map((copy) => copy.text) ?? []).toEqual(expected);
  },
);

test.each(["type", "quote", "return", "later", "peer", "accepted", "local", "denied"])(
  "the first successful write after leaving a full store protects the right selection (%s)",
  async (kind) => {
    const a = await openEditor();
    a.set(original);
    const input = a.begin();
    if (kind === "later") input.write(original + "ㅎ");
    const set = Storage.prototype.setItem;
    const quota = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
      if (key === DRAFT_KEY && value.includes(original)) throw new DOMException("quota", "QuotaExceededError");
      set.call(this, key, value);
    });
    input.write("ㅎ");
    await input.finish(true);
    expect(a.failed()).toBe(true);
    expect(saved().text[id]).toBe(kind === "later" ? original + "ㅎ" : original);
    quota.mockRestore();
    const b = await openEditor();
    if (kind === "peer") b.set("다른 창의 글");
    if (kind === "accepted") expect(await b.accept(input)).toBe(true);
    if (kind === "local") expect(await a.accept(input)).toBe(true);
    if (kind === "denied") {
      vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
        throw new DOMException("quota", "QuotaExceededError");
      });
      expect(await a.accept(input)).toBe(false);
    }
    if (kind === "quote") expect(await a.appendQuote("인용")).toBe("added");
    else if (kind === "return") a.putLast("회수");
    else a.set("하");
    await navigator.locks.request(DRAFT_KEY, () => {});
    const expected = kind === "quote" ? "ㅎ\n인용" : kind === "return" ? "ㅎ\n\n회수" : "하";
    expect(saved().text[id]).toBe(expected);
    expect(a.failed()).toBeFalsy();
    if (kind === "peer") expect(saved().copies?.[id]).toMatchObject([{ text: "다른 창의 글" }]);
    else if (["accepted", "local", "denied"].includes(kind)) expect(saved().copies?.[id]).toBeUndefined();
    else {
      expect(saved().copies?.[id]).toMatchObject([{ text: original, stamp: input.stamp }]);
      expect(await b.accept(input)).toBe(true);
      expect(saved().copies?.[id]).toBeUndefined();
      expect(saved().text[id]).toBe(expected);
    }
  },
);

test.each(["append", "replace", "accepted", "late"])(
  "a failed first replacement can start on another editor's unfinished text (%s)",
  async (kind) => {
    const a = await openEditor();
    a.set(original);
    const outer = a.begin();
    const previous = kind === "append" ? original + "ㅎ" : "ㅎ";
    outer.write(previous);
    const existing = saved().copies?.[id]?.[0];
    const b = await openEditor();
    const inner = b.begin();
    vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
      throw new DOMException("quota", "QuotaExceededError");
    });
    inner.write("ㄴ");
    if (kind === "accepted") expect(await b.accept(inner)).toBe(true);
    await inner.finish(true);
    if (kind === "late") expect(await b.accept(inner)).toBe(true);
    const reopened = await openEditor();
    expect(reopened.text()).toBe("ㄴ");
    const copies = reopened.copies() ?? [];
    if (existing) expect(copies[0]).toEqual(existing);
    const expected = kind === "accepted" || kind === "late" ? [] : [previous];
    expect(copies.slice(existing ? 1 : 0).map((copy) => copy.text)).toEqual(expected);
    expect(saved().inputs?.[id]).toBeUndefined();
  },
);

test.each(["interrupted", "legacy", "confirmed", "accepted"])(
  "a second replacement after a failed cancellation retires the original only on confirmation (%s)",
  async (kind) => {
    if (kind === "legacy") localStorage.setItem(DRAFT_KEY, JSON.stringify({ state: { text: { [id]: original } } }));
    const a = await openEditor();
    if (kind !== "legacy") a.set(original);
    const first = a.begin();
    first.write("ㅎ");
    const quota = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new DOMException("quota", "QuotaExceededError");
    });
    first.write(original);
    await first.finish();
    quota.mockRestore();
    expect(a.text()).toBe(original);
    const held = saved().copies?.[id];
    expect(held).toMatchObject([{ text: original }]);
    expect(held?.[0]?.stamp).toBe(first.stamp);
    const next = a.begin();
    next.write("ㄴ");
    if (kind === "accepted") expect(await a.accept(first)).toBe(true);
    await next.finish(kind !== "confirmed");
    expect(saved().text[id]).toBe("ㄴ");
    expect(saved().copies?.[id]).toEqual(kind === "interrupted" || kind === "legacy" ? held : undefined);
    expect(saved().inputs?.[id]).toBeUndefined();
  },
);

test.each(["local", "peer", "cancel", "denied"])(
  "a retry respects whether the saved selection was dismissed (%s)",
  async (kind) => {
    const a = await openEditor();
    a.set(original);
    const input = a.begin();
    input.write("ㅎ");
    const copy = saved().copies?.[id]?.[0]!;
    const quota = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new DOMException("quota", "QuotaExceededError");
    });
    input.write(kind === "cancel" ? original : "하");
    await input.finish(kind !== "cancel");
    expect(a.failed()).toBe(true);
    if (kind !== "denied") quota.mockRestore();
    if (kind === "peer") await openEditor();
    const { dismissCopy } = await import("./draftCopies");
    expect(await dismissCopy(id, copy)).toBe(kind !== "denied");
    if (kind === "denied") quota.mockRestore();
    expect(saved().text[id]).toBe("ㅎ");
    const next = kind === "cancel" ? original + "!" : "한";
    a.set(next);
    await navigator.locks.request(DRAFT_KEY, () => {});
    expect(saved().text[id]).toBe(next);
    expect(a.failed()).toBeFalsy();
    expect((await openEditor()).copies()).toEqual(kind === "denied" ? [copy] : undefined);
  },
);

test.each([false, true])("a peer can dismiss the original before interruption (retry %s)", async (retry) => {
  const a = await openEditor();
  a.set(original);
  const input = a.begin();
  input.write("ㅎ");
  const copy = saved().copies?.[id]?.[0]!;
  if (retry) {
    vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
      throw new DOMException("quota", "QuotaExceededError");
    });
    input.write("하");
  }
  await openEditor();
  const { dismissCopy } = await import("./draftCopies");
  expect(await dismissCopy(id, copy)).toBe(true);
  if (!retry) input.write("하");
  await input.finish(true);
  expect(saved().text[id]).toBe("하");
  expect(saved().copies?.[id]).toBeUndefined();
  expect(saved().inputs?.[id]).toBeUndefined();
});

test.each([
  "once",
  "type",
  "quote",
  "return",
  "accepted",
  "late",
  "dismiss",
  "append",
  "confirmed",
  "empty",
  "older",
  "olderFirst",
  "olderLate",
  "same",
])("an interrupted replacement protects a prior unsaved edit (%s)", async (kind) => {
  const a = await openEditor();
  const local = original + " + 미저장 문장";
  if (kind !== "empty") a.set(original);
  const older = { text: a.text(), stamp: a.stamp(), version: 1 };
  const set = Storage.prototype.setItem;
  const quota = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
    if (key === DRAFT_KEY && value.includes(local)) throw new DOMException("quota", "QuotaExceededError");
    set.call(this, key, value);
  });
  a.set(local);
  await navigator.locks.request(DRAFT_KEY, () => {});
  await Promise.resolve();
  expect(a.failed()).toBe(true);
  const full = ["type", "quote", "return"].includes(kind);
  if (!full) quota.mockRestore();
  if (kind === "olderFirst") expect(await a.accept(older)).toBe(true);
  const input = a.begin();
  const next = kind === "append" ? local + "ㅎ" : kind === "same" ? original : "ㅎ";
  input.write(next);
  if (kind === "accepted") expect(await a.accept(input)).toBe(true);
  if (kind === "older") expect(await a.accept(older)).toBe(true);
  await input.finish(kind !== "confirmed");
  if (kind === "olderLate") expect(await a.accept(older)).toBe(true);
  if (full) {
    expect(a.failed()).toBe(true);
    expect(saved().text[id]).toBe(original);
    quota.mockRestore();
    if (kind === "quote") expect(await a.appendQuote("인용")).toBe("added");
    else if (kind === "return") a.putLast("회수");
    else a.set("하");
    await navigator.locks.request(DRAFT_KEY, () => {});
  }
  const expected = kind === "quote" ? "ㅎ\n인용" : kind === "return" ? "ㅎ\n\n회수" : kind === "type" ? "하" : next;
  expect(a.failed()).toBeFalsy();
  expect(saved().text[id]).toBe(expected);
  const copies = saved().copies?.[id] ?? [];
  const protectedText = !["accepted", "confirmed", "append"].includes(kind);
  const prior = ["empty", "older", "olderFirst", "olderLate", "same"].includes(kind) ? [] : [original];
  expect(copies.map((copy) => copy.text).sort()).toEqual([...prior, ...(protectedText ? [local] : [])].sort());
  const copy = copies.find((item) => item.text === local);
  if (protectedText) expect(copy?.stamp).toBe(input.stamp);
  if (kind === "late") expect(await a.accept(input)).toBe(true);
  if (kind === "dismiss") {
    const { dismissCopy } = await import("./draftCopies");
    expect(await dismissCopy(id, copy!)).toBe(true);
    a.set("하");
  }
  if (kind === "late" || kind === "dismiss")
    expect((await openEditor()).copies()?.map((item) => item.text)).toEqual([original]);
});
