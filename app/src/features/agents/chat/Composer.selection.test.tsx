import { act, cleanup, fireEvent } from "@testing-library/react";
import { useDraftCopies } from "../detail/draftCopies";
import { DRAFT_KEY, stored } from "../detail/draftStorage";
import {
  appendQuote,
  composingDrafts,
  draftOf,
  draftTasks,
  dropDrafts,
  putLast,
  stampOf,
  takeSent,
  useDrafts,
  useSending,
} from "../detail/drafts";
import { writing } from "../detail/writing";
import { markDeleted, useDeleted } from "../history/deleted";
import { chatTask } from "../test-fixtures";
import { forgetWindow } from "./submission";
import { mount } from "./test-composer";
import { boxText, chatEditor, composeText } from "./testing";

const original = "선택한 긴 원문".repeat(40);

beforeEach(async () => {
  localStorage.clear();
  await useDrafts.persist.rehydrate();
  useDrafts.setState({ text: {}, marks: {}, stamps: {}, revisions: {} });
  useDraftCopies.setState({ copies: {}, failed: {} });
  useSending.setState({ keys: {} });
  forgetWindow();
});
afterEach(cleanup);

test.each(["interrupted", "confirmed", "cancelled", "accepted", "late"])(
  "switching tasks while replacing a selection retains only an unfinished, unsent original (%s)",
  async (kind) => {
    const chat = await mount();
    useDrafts.getState().set("d", "다른 작업의 글");
    chat.type(original);
    const sending = kind === "accepted" || kind === "late";
    if (sending) {
      chat.press();
      await chat.sent(1);
    }
    const left = chat.box();
    act(() => chatEditor().dispatch({ selection: { anchor: 0, head: original.length } }));
    fireEvent.compositionStart(left);
    composeText("ㅎ", original.length);
    expect(stored()?.copies?.c?.map((copy) => copy.text)).toEqual([original]);
    if (kind === "accepted") await chat.answer();
    if (kind === "cancelled") composeText(original, 1);
    fireEvent.keyDown(left, { key: "Enter", ctrlKey: true, isComposing: true });
    if (kind === "confirmed") fireEvent.compositionEnd(left);
    chat.show({ task: chatTask("d") });
    if (kind !== "confirmed") fireEvent.compositionEnd(left);
    fireEvent.keyUp(left, { key: "Enter", ctrlKey: true });
    await act(async () => {
      await navigator.locks.request(DRAFT_KEY, () => {});
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(boxText()).toBe("다른 작업의 글");
    expect(composingDrafts.has("c")).toBe(false);
    expect(stored()?.inputs?.c).toBeUndefined();
    expect(stored()?.inputOwners?.c).toBeUndefined();
    if (kind === "late") {
      expect(stored()?.copies?.c?.map((copy) => copy.text)).toEqual([original]);
      await chat.answer();
    }
    chat.show({});
    const expected = kind === "cancelled" ? original : "ㅎ";
    expect(boxText()).toBe(expected);
    expect(stored()?.text.c).toBe(expected);
    const copies = kind === "interrupted" ? [original] : [];
    expect(stored()?.copies?.c?.map((copy) => copy.text) ?? []).toEqual(copies);
    expect(useDraftCopies.getState().copies.c?.map((copy) => copy.text) ?? []).toEqual(copies);
    expect(chat.wire.requests("agents.submit")).toHaveLength(sending ? 1 : 0);
  },
);

test.each([false, true])("a second composition respects whether the first one ended (%s)", async (ended) => {
  const chat = await mount();
  chat.type(original);
  act(() => chatEditor().dispatch({ selection: { anchor: 0, head: original.length } }));
  fireEvent.compositionStart(chat.box());
  composeText("ㅎ", original.length);
  fireEvent.keyDown(chat.box(), { key: "Enter", ctrlKey: true, isComposing: true });
  if (ended) fireEvent.compositionEnd(chat.box());
  fireEvent.compositionStart(chat.box());
  composeText("ㄴ");
  fireEvent.compositionEnd(chat.box());
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
    await navigator.locks.request(DRAFT_KEY, () => {});
  });
  expect(boxText()).toBe("ㅎㄴ");
  expect(stored()?.text.c).toBe("ㅎㄴ");
  expect(stored()?.inputs?.c).toBeUndefined();
  expect(stored()?.copies?.c?.map((copy) => copy.text) ?? []).toEqual(ended ? [] : [original]);
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
});

test("switching tasks after a failed edit retains the unsaved selection and the older draft", async () => {
  const chat = await mount();
  const previous = "저장본";
  chat.type(previous);
  const set = Storage.prototype.setItem;
  const quota = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
    if (key === DRAFT_KEY) throw new DOMException("quota", "QuotaExceededError");
    set.call(this, key, value);
  });
  const local = previous + " + 미저장 문장";
  chat.type(local);
  await act(async () => navigator.locks.request(DRAFT_KEY, () => {}));
  expect(useDraftCopies.getState().failed.c).toBe(true);
  expect(stored()?.text.c).toBe(previous);
  quota.mockRestore();
  const writes = vi.spyOn(Storage.prototype, "setItem");
  act(() => chatEditor().dispatch({ selection: { anchor: 0, head: local.length } }));
  fireEvent.compositionStart(chat.box());
  composeText("ㅎ", local.length);
  chat.show({ task: chatTask("d") });
  await act(async () => navigator.locks.request(DRAFT_KEY, () => {}));
  expect(writes.mock.calls.filter(([key]) => key === DRAFT_KEY)).toHaveLength(1);
  expect(boxText()).toBe("");
  chat.show({});
  expect(boxText()).toBe("ㅎ");
  expect(stored()?.text.c).toBe("ㅎ");
  const copies = [previous, local].sort();
  expect(
    stored()
      ?.copies?.c?.map((copy) => copy.text)
      .sort(),
  ).toEqual(copies);
  expect(
    useDraftCopies
      .getState()
      .copies.c?.map((copy) => copy.text)
      .sort(),
  ).toEqual(copies);
  expect(useDraftCopies.getState().failed.c).toBeFalsy();
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
});

function fillStorage() {
  const set = Storage.prototype.setItem;
  return vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
    if (key === DRAFT_KEY) throw new DOMException("quota", "QuotaExceededError");
    set.call(this, key, value);
  });
}

const flush = () => act(async () => navigator.locks.request(DRAFT_KEY, () => {}));
function replaceSelection(letter: string) {
  const view = chatEditor();
  const end = view.state.doc.length;
  act(() => view.dispatch({ selection: { anchor: 0, head: end } }));
  fireEvent.compositionStart(view.contentDOM);
  composeText(letter, end);
}

test.each(["two", "full", "acceptFirst", "acceptPrevious"])(
  "separate interruptions during a storage failure protect every unsent selection (%s)",
  async (kind) => {
    const chat = await mount();
    const previous = "저장한 글";
    const first = "미저장 첫 문장";
    const second = "미저장 둘째 문장";
    chat.type(previous);
    const version = draftOf("c").version;
    const older = stampOf("c");
    const quota = fillStorage();
    chat.type(first);
    await flush();
    expect(useDraftCopies.getState().failed.c).toBe(true);
    if (kind === "acceptPrevious")
      await act(async () => {
        expect(await writing(() => takeSent("c", previous, version, older))).toBe(false);
      });
    const firstStamp = stampOf("c");
    replaceSelection("ㅎ");
    chat.show({ task: chatTask("d") });
    await flush();
    expect(useDraftCopies.getState().failed.c).toBe(true);
    chat.show({});
    chat.type(second);
    await flush();
    const secondStamp = stampOf("c");
    if (kind !== "full") quota.mockRestore();
    replaceSelection("ㄴ");
    chat.show({ task: chatTask("d") });
    await flush();
    if (kind === "full") {
      expect(useDraftCopies.getState().failed.c).toBe(true);
      expect(stored()?.text.c).toBe(previous);
      quota.mockRestore();
      await act(async () => {
        expect(await writing(() => appendQuote("c", "인용", () => true))).toBe("added");
      });
    }
    expect(useDraftCopies.getState().failed.c).toBeFalsy();
    if (kind === "acceptFirst")
      await act(async () => {
        expect(await writing(() => takeSent("c", first, version + 1, firstStamp))).toBe(true);
      });
    expect(stored()?.text.c).toBe(kind === "full" ? "ㄴ\n인용" : "ㄴ");
    const copies = stored()?.copies?.c ?? [];
    const expected = [second];
    if (kind !== "acceptPrevious") expected.push(previous);
    if (kind !== "acceptFirst") expected.push(first);
    expect(copies.map((copy) => copy.text).sort()).toEqual(expected.sort());
    expect(copies.find((copy) => copy.text === second)?.stamp).toBe(secondStamp);
    expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  },
);

test.each(["letter", "retry", "quote", "return", "compose"])(
  "an empty intermediate letter cannot hide an unsaved selection (%s)",
  async (kind) => {
    const chat = await mount();
    const quota = fillStorage();
    chat.type(original);
    await flush();
    const stamp = stampOf("c");
    if (kind === "letter") quota.mockRestore();
    replaceSelection("");
    if (kind === "retry") {
      composeText("ㅎ");
      composeText("", 1);
      quota.mockRestore();
    }
    const direct = kind === "letter" || kind === "retry";
    if (direct) composeText("하");
    chat.show({ task: chatTask("d") });
    await flush();
    if (!direct) {
      expect(useDraftCopies.getState().failed.c).toBe(true);
      quota.mockRestore();
      chat.show({});
      if (kind === "compose") {
        fireEvent.compositionStart(chat.box());
        composeText("ㄴ");
        fireEvent.compositionEnd(chat.box());
      } else if (kind === "return") act(() => putLast("c", "회수"));
      else
        await act(async () => {
          expect(await writing(() => appendQuote("c", "인용", () => true))).toBe("added");
        });
      await flush();
    }
    expect(stored()?.text.c).toBe(direct ? "하" : kind === "compose" ? "ㄴ" : kind === "quote" ? "인용" : "회수");
    expect(stored()?.copies?.c).toMatchObject([{ text: original, stamp }]);
    expect(useDraftCopies.getState().failed.c).toBeFalsy();
  },
);

test("a peer cannot replace an empty draft with a pending selection", async () => {
  const chat = await mount();
  const quota = fillStorage();
  chat.type(original);
  await flush();
  replaceSelection("");
  chat.show({ task: chatTask("d") });
  await flush();
  quota.mockRestore();
  const peer = "다른 창에서 입력한 글";
  const key = DRAFT_KEY;
  const oldValue = localStorage.getItem(key);
  const newValue = JSON.stringify({ state: { text: { c: peer }, stamps: { c: "peer" }, marks: {} }, version: 0 });
  localStorage.setItem(key, newValue);
  act(() => void window.dispatchEvent(new StorageEvent("storage", { key, oldValue, newValue })));
  chat.show({});
  await act(async () => {
    expect(await writing(() => appendQuote("c", "인용", () => true))).toBe("added");
  });
  expect(stored()?.text.c).toBe("인용");
  expect(
    stored()
      ?.copies?.c?.map((copy) => copy.text)
      .sort(),
  ).toEqual([peer, original].sort());
});

test("a late receipt keeps a retyped selection with the same words and a different stamp", async () => {
  const chat = await mount();
  chat.type(original);
  const old = stampOf("c");
  const version = draftOf("c").version;
  const quota = fillStorage();
  chat.type(original + "!");
  chat.type(original);
  await flush();
  const local = stampOf("c");
  expect(local).not.toBe(old);
  quota.mockRestore();
  replaceSelection("ㅎ");
  chat.show({ task: chatTask("d") });
  await flush();
  await act(async () => {
    expect(await writing(() => takeSent("c", original, version, old))).toBe(true);
  });
  expect(stored()?.text.c).toBe("ㅎ");
  expect(stored()?.copies?.c).toMatchObject([{ text: original, stamp: local }]);
});

const finishComposition = async () => {
  fireEvent.compositionEnd(chatEditor().contentDOM);
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
    await navigator.locks.request(DRAFT_KEY, () => {});
  });
};

test.each(["adopt", "full", "peer", "ignored"])(
  "adopting an identical final letter protects pending selections (%s)",
  async (kind) => {
    const chat = await mount();
    const previous = kind === "peer" ? "/review 한" : "한";
    const mark = kind === "peer" ? { origin: "typed" as const, name: "review" } : { origin: "outside" as const };
    act(() => useDrafts.getState().write("c", previous, mark));
    const stamp = stampOf("c");
    if (kind === "peer") {
      const state = { ...stored(), inputs: { c: "peer-before" }, inputOwners: { c: "peer-owner" } };
      localStorage.setItem(DRAFT_KEY, JSON.stringify({ state, version: 0 }));
    }
    const quota = fillStorage();
    chat.type(original);
    await flush();
    const local = stampOf("c");
    replaceSelection("ㅎ");
    chat.show({ task: chatTask("d") });
    await flush();
    expect(useDraftCopies.getState().failed.c).toBe(true);
    chat.show({});
    if (kind === "ignored") quota.mockImplementation(() => {});
    else if (kind !== "full") quota.mockRestore();
    replaceSelection(previous);
    await finishComposition();
    expect(boxText()).toBe(previous);
    expect(stampOf("c")).toBe(stamp);
    expect(useDrafts.getState().marks.c).toEqual(mark);
    expect(stored()?.stamps?.c).toBe(stamp);
    if (kind === "peer")
      expect(stored()).toMatchObject({ inputs: { c: "peer-before" }, inputOwners: { c: "peer-owner" } });
    if (kind === "full" || kind === "ignored") {
      expect(useDraftCopies.getState().failed.c).toBe(true);
      expect(stored()?.copies?.c).toBeUndefined();
      quota.mockRestore();
      chat.type("새 글");
      await flush();
    }
    expect(stored()?.copies?.c ?? []).toContainEqual(expect.objectContaining({ text: original, stamp: local }));
    expect(useDraftCopies.getState().failed.c).toBeFalsy();
    expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  },
);

test.each(["empty", "ignored", "rehydrate"])(
  "a pending selection alone keeps the storage warning (%s)",
  async (kind) => {
    const chat = await mount();
    const quota = fillStorage();
    chat.type(original);
    await flush();
    replaceSelection("");
    chat.show({ task: chatTask("d") });
    await flush();
    chat.show({});
    expect(useDraftCopies.getState().failed.c).toBe(true);
    if (kind === "empty") {
      fireEvent.compositionStart(chat.box());
      await finishComposition();
    } else if (kind === "rehydrate") {
      await act(async () => {
        await useDrafts.persist.rehydrate();
      });
    } else {
      quota.mockImplementation(() => {});
      chat.type("하");
      await flush();
    }
    expect(useDraftCopies.getState().failed.c).toBe(true);
    quota.mockRestore();
    chat.type("새 글");
    await flush();
    expect(stored()?.copies?.c).toMatchObject([{ text: original }]);
    expect(useDraftCopies.getState().failed.c).toBeFalsy();
  },
);

test.each(["active", "queued", "deleted"])(
  "a late composition cannot recreate a dropped task's pending selections (%s)",
  async (when) => {
    const chat = await mount();
    const quota = fillStorage();
    chat.type(original);
    await flush();
    replaceSelection("ㅎ");
    quota.mockRestore();
    const old = useDeleted.getState();
    try {
      const drop = () => dropDrafts(new Set(["c"]));
      if (when === "active") {
        act(drop);
        await flush();
        chat.show({ task: chatTask("d") });
      } else {
        await navigator.locks.request(DRAFT_KEY, () => {
          chat.show({ task: chatTask("d") });
          expect(composingDrafts.has("c")).toBe(false);
          act(() => {
            if (when === "deleted") markDeleted(["c"]);
            drop();
          });
        });
      }
      await flush();
      expect(draftTasks()).not.toContain("c");
      expect(useDraftCopies.getState().failed.c).toBeFalsy();
      expect(stored()?.copies?.c).toBeUndefined();
      expect(stored()?.text.c).toBeUndefined();
      expect(composingDrafts.has("c")).toBe(false);
      expect(chat.wire.requests("agents.submit")).toHaveLength(0);
    } finally {
      useDeleted.setState(old, true);
      act(() => dropDrafts(new Set(["c"])));
    }
  },
);
