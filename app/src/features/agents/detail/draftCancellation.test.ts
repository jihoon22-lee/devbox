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
