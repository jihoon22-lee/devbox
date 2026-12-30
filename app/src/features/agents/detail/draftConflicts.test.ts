import { useDraftCopies } from "./draftCopies";
import { acknowledgeInput, activeEditors } from "./draftInput";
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
  takeSent,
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

test.each(["empty", "restored", "quota", "legacy"])(
  "finishing a composition leaves the other editor's saved marker intact (%s)",
  async (kind) => {
    const text = kind === "empty" ? "" : first;
    if (!text) useDrafts.getState().set(id, text);
    const here = { text, stamp: stampOf(id), editor: true, saved: true };
    const there = { ...here };
    const b = await peer();
    const other = await import("./drafts");
    const { activeEditors: editors } = await import("./draftInput");
    activeEditors.set(id, here);
    composingDrafts.add(id);
    editors.set(id, there);
    other.composingDrafts.add(id);
    const typed = { origin: "typed" } as const;
    if (kind === "quota" || kind === "restored") {
      if (kind === "quota")
        vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
          throw new Error("quota");
        });
      useDrafts.getState().write(id, text + "ㄱ", typed, here);
      useDrafts.getState().write(id, text, typed, here);
    }
    b.write(id, text + "ㅎ", typed, there);
    if (kind === "legacy") {
      const old = JSON.parse(localStorage.getItem(DRAFT_KEY)!);
      delete old.state.inputOwners;
      localStorage.setItem(DRAFT_KEY, JSON.stringify(old));
    }
    const saved = localStorage.getItem(DRAFT_KEY);
    finishEditorInput(id, here);
    await navigator.locks.request(DRAFT_KEY, () => {});
    expect(localStorage.getItem(DRAFT_KEY)).toBe(saved);
    b.write(id, text + "한", typed, there);
    other.finishEditorInput(id, there);
    await navigator.locks.request(DRAFT_KEY, () => {});
    expect(held().text[id]).toBe(text + "한");
    expect(held().inputs?.[id]).toBeUndefined();
    expect(held().inputOwners?.[id]).toBeUndefined();
  },
);

test("an acknowledgement before the first edit leaves no marker after cancellation", async () => {
  const input = { text: first, stamp: stampOf(id), editor: true, saved: true };
  activeEditors.set(id, input);
  composingDrafts.add(id);
  expect(await writing(() => acknowledgeInput(id, input.stamp))).toBe(true);
  expect(held().inputs?.[id]).toBe("!" + input.stamp);
  finishEditorInput(id, input);
  await navigator.locks.request(DRAFT_KEY, () => {});
  expect(held().text[id]).toBeUndefined();
  expect(held().inputs?.[id]).toBeUndefined();
  expect(held().inputOwners?.[id]).toBeUndefined();
});

test("a queued edit still owns its marker when the next syllable has started", async () => {
  const markers: (string | undefined)[] = [];
  await navigator.locks.request(DRAFT_KEY, () => {
    for (const letter of ["하", "나"]) {
      const input = { text: draftOf(id).text, stamp: stampOf(id), editor: true, saved: sharedDraft(id) === "same" };
      activeEditors.set(id, input);
      composingDrafts.add(id);
      useDrafts.getState().write(id, input.text + letter, { origin: "typed" }, input);
      finishEditorInput(id, input);
      void writing(() => markers.push(held().inputs?.[id]));
    }
  });
  await navigator.locks.request(DRAFT_KEY, () => {});
  expect(held().text[id]).toBe(first + "하나");
  expect(markers).toEqual([undefined, undefined]);
  expect(held().inputOwners?.[id]).toBeUndefined();
});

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

test.each(["before", "after"])(
  "the composing window remembers an acceptance %s its idle peer finishes the same revision",
  async (when) => {
    const version = draftOf(id).version;
    const idle = { text: first, stamp: stampOf(id), editor: true, saved: true };
    const b = await peer();
    const other = await import("./drafts");
    const { activeEditors: editors } = await import("./draftInput");
    const typing = { ...idle };
    activeEditors.set(id, idle);
    composingDrafts.add(id);
    editors.set(id, typing);
    other.composingDrafts.add(id);
    const edit = (text: string) => b.write(id, text, { origin: "typed" }, typing);
    const accept = () => writing(() => takeSent(id, first, version, idle.stamp));

    edit(first + "ㅎ");
    expect(held().inputs?.[id]).toBe(idle.stamp);
    if (when === "before") expect(await accept()).toBe(true);
    finishEditorInput(id, idle);
    await navigator.locks.request(DRAFT_KEY, () => {});
    if (when === "after") expect(await accept()).toBe(true);
    expect(held().text[id]).toBe(first + "ㅎ");

    // The other window cancels its syllable after one more intermediate save.
    edit(first + "하");
    expect(held().text[id]).toBe(first + "하");
    edit(first);
    other.finishEditorInput(id, typing);
    await navigator.locks.request(DRAFT_KEY, () => {});
    expect(other.draftOf(id).text).toBe("");
    expect(held().text[id]).toBeUndefined();
    expect(held().inputs?.[id]).toBeUndefined();
  },
);

test.each(["before", "during", "after"])(
  "a second composition on an intermediate letter cannot lose the original acceptance (%s)",
  async (when) => {
    const original = { text: first, stamp: stampOf(id), editor: true, saved: true };
    const version = draftOf(id).version;
    const accept = () => writing(() => takeSent(id, first, version, original.stamp));
    const typed = { origin: "typed" } as const;
    const write = (text: string) => useDrafts.getState().write(id, text, typed, original);
    activeEditors.set(id, original);
    composingDrafts.add(id);
    write(first + "ㅎ");
    const middle = { text: first + "ㅎ", stamp: stampOf(id), editor: true, saved: true };
    if (when === "before") expect(await accept()).toBe(true);

    // The new window opened on the intermediate revision and cancels back to it.
    const a = await peer();
    const other = await import("./drafts");
    const { activeEditors: editors } = await import("./draftInput");
    editors.set(id, middle);
    other.composingDrafts.add(id);
    a.write(id, middle.text + "ㄴ", typed, middle);
    expect(held().text[id]).toBe(middle.text + "ㄴ");
    if (when === "during") expect(await accept()).toBe(true);
    a.write(id, middle.text, typed, middle);
    other.finishEditorInput(id, middle);
    await navigator.locks.request(DRAFT_KEY, () => {});
    expect(held().stamps?.[id]).toBe(middle.stamp);
    if (when === "after") expect(await accept()).toBe(true);

    write(first + "하");
    expect(held().text[id]).toBe(first + "하");
    write(first);
    finishEditorInput(id, original);
    await navigator.locks.request(DRAFT_KEY, () => {});
    expect(draftOf(id).text).toBe("");
    expect(held().text[id]).toBeUndefined();
    expect(held().inputs?.[id]).toBeUndefined();
  },
);

test.each(["once", "full", "accepted"])(
  "a failed cancellation write cannot turn the editor's own intermediate letter into a peer draft (%s)",
  async (kind) => {
    const text = "선택한 긴 원문".repeat(40);
    const typed = { origin: "typed" } as const;
    const here = useDrafts.getState();
    here.write(id, text, typed);
    const input = { text, stamp: stampOf(id), editor: true, saved: true };
    const version = draftOf(id).version;
    activeEditors.set(id, input);
    composingDrafts.add(id);
    here.write(id, "ㅎ", typed, input);
    expect(held().text[id]).toBe("ㅎ");
    const accepted = kind === "accepted";
    if (accepted) expect(await writing(() => takeSent(id, text, version, input.stamp))).toBe(true);

    const set = Storage.prototype.setItem;
    let failed = false;
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
      if (key === DRAFT_KEY && (!failed || (kind === "full" && value.includes(text)))) {
        failed = true;
        throw new DOMException("quota", "QuotaExceededError");
      }
      set.call(this, key, value);
    });
    here.write(id, text, typed, input);
    expect(failed).toBe(true);
    finishEditorInput(id, input);
    await navigator.locks.request(DRAFT_KEY, () => {});
    expect(draftOf(id).text).toBe(accepted ? "" : text);
    if (kind === "full") {
      expect(held().copies?.[id]?.map((copy) => copy.text)).toEqual([text]);
      expect(useDraftCopies.getState().failed[id]).toBe(true);
    } else {
      expect(held().copies?.[id]).toBeUndefined();
      expect(held().text[id]).toBe(accepted ? undefined : text);
      expect(held().stamps?.[id]).toBe(accepted ? undefined : input.stamp);
      expect(held().inputs?.[id]).toBeUndefined();
      expect(useDraftCopies.getState().failed[id]).toBeFalsy();
    }
  },
);

async function startOnIntermediate(text: string) {
  const version = draftOf(id).version;
  const original = { text: draftOf(id).text, stamp: stampOf(id), editor: true, saved: true };
  activeEditors.set(id, original);
  composingDrafts.add(id);
  const typed = { origin: "typed" } as const;
  const write = (value: string) => useDrafts.getState().write(id, value, typed, original);
  write(text);
  const a = await peer();
  const other = await import("./drafts");
  const { activeEditors: editors } = await import("./draftInput");
  const middle = { text, stamp: other.stampOf(id), editor: true, saved: true };
  expect(other.draftOf(id).text).toBe(text);
  editors.set(id, middle);
  other.composingDrafts.add(id);
  const finishPeer = async () => {
    other.finishEditorInput(id, middle);
    await navigator.locks.request(DRAFT_KEY, () => {});
  };
  const cancelPeer = async () => {
    a.write(id, text + "ㄴ", typed, middle);
    expect(held().text[id]).toBe(text + "ㄴ");
    a.write(id, text, typed, middle);
    await finishPeer();
    expect(held().stamps?.[id]).toBe(middle.stamp);
  };
  const finish = async () => {
    finishEditorInput(id, original);
    await navigator.locks.request(DRAFT_KEY, () => {});
  };
  return { original, version, write, finish, a, other, middle, finishPeer, cancelPeer };
}

test("a late original acceptance cannot revive a newer accepted intermediate letter", async () => {
  const { original, version, finish, a, other, middle, finishPeer } = await startOnIntermediate(first + "ㅎ");
  const next = other.draftOf(id).version;
  expect(await writing(() => other.takeSent(id, middle.text, next, middle.stamp))).toBe(true);
  expect(held().text[id]).toBeUndefined();
  expect(await writing(() => takeSent(id, first, version, original.stamp))).toBe(true);
  await finishPeer();
  a.set(id, changed);
  expect(held().text[id]).toBe(changed);
  await finish();
  expect([draftOf(id).text, held().text[id]]).toEqual([changed, changed]);
  expect(held().copies?.[id]).toBeUndefined();
});

test("an earlier deletion cannot hide a peer's later acceptance after nested cancellation", async () => {
  const prior = stampOf(id);
  expect(await writing(() => takeSent(id, first, draftOf(id).version, prior))).toBe(true);
  useDrafts.getState().set(id, first);
  expect(stampOf(id)).not.toBe(prior);
  const { original, version, write, finish, other, cancelPeer } = await startOnIntermediate(first + "ㅎ");
  await cancelPeer();
  expect(await writing(() => other.takeSent(id, first, version, original.stamp))).toBe(true);
  write(first + "하");
  expect(held().text[id]).toBe(first + "하");
  write(first);
  await finish();
  expect(draftOf(id).text).toBe("");
  expect(held().text[id]).toBeUndefined();
  expect(held().inputs?.[id]).toBeUndefined();
});

test("a failed cancellation after a peer cancels on the intermediate letter restores the original", async () => {
  const text = "선택한 긴 원문".repeat(40);
  useDrafts.getState().set(id, text);
  const { original, write, finish, cancelPeer } = await startOnIntermediate("ㅎ");
  await cancelPeer();
  const quota = vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new DOMException("quota", "QuotaExceededError");
  });
  write(text);
  expect(quota).toHaveBeenCalledTimes(1);
  await finish();
  expect(draftOf(id).text).toBe(text);
  expect(held().text[id]).toBe(text);
  expect(held().stamps?.[id]).toBe(original.stamp);
  expect(held().inputs?.[id]).toBeUndefined();
  expect(held().copies?.[id]).toBeUndefined();
  expect(useDraftCopies.getState().failed[id]).toBeFalsy();
});

test("a third window can confirm the original while a nested editor has deleted the intermediate letter", async () => {
  const { original, version, write, finish, a, middle, finishPeer } = await startOnIntermediate(first + "ㅎ");
  const typed = { origin: "typed" } as const;
  a.write(id, "", typed, middle);
  expect(held().text[id]).toBeUndefined();
  await peer();
  const third = await import("./drafts");
  expect(await writing(() => third.takeSent(id, first, version, original.stamp))).toBe(true);
  a.write(id, middle.text, typed, middle);
  await finishPeer();
  write(first + "하");
  expect(held().text[id]).toBe(first + "하");
  write(first);
  await finish();
  expect(draftOf(id).text).toBe("");
  expect(held().text[id]).toBeUndefined();
  expect(held().inputs?.[id]).toBeUndefined();
  expect(held().inputParents?.[id]).toBeUndefined();
});

test.each(["during", "after"])("the first editor finishes %s the nested cancellation write", async (when) => {
  const { finish, a, middle, finishPeer } = await startOnIntermediate(first + "ㅎ");
  const typed = { origin: "typed" } as const;
  const next = middle.text + "ㄴ";
  a.write(id, next, typed, middle);
  if (when === "during") {
    await finish();
    expect(held().text[id]).toBe(next);
  }
  a.write(id, middle.text, typed, middle);
  if (when === "after") await finish();
  await finishPeer();
  expect(held().text[id]).toBe(middle.text);
  expect(held().stamps?.[id]).toBe(middle.stamp);
  expect(held().inputs?.[id]).toBeUndefined();
  expect(held().inputOwners?.[id]).toBeUndefined();
  expect(held().inputParents?.[id]).toBeUndefined();
  expect(held().copies?.[id]).toBeUndefined();
});

test.each(["delete", "edit"])("an ordinary %s releases all nested composition markers", async (kind) => {
  const { a, middle, other } = await startOnIntermediate(first + "ㅎ");
  a.write(id, middle.text + "ㄴ", { origin: "typed" }, middle);
  const parents = held().inputParents?.[id];
  if (kind === "delete") dropDrafts(new Set([id]));
  else a.set(id, changed);
  await navigator.locks.request(DRAFT_KEY, () => {});
  expect(held().inputs?.[id]).toBeUndefined();
  expect(held().inputOwners?.[id]).toBeUndefined();
  expect(held().inputParents?.[id]).toBeUndefined();
  activeEditors.delete(id);
  composingDrafts.delete(id);
  (await import("./draftInput")).activeEditors.delete(id);
  other.composingDrafts.delete(id);
  expect(parents).toHaveLength(1);
  expect(JSON.stringify(parents)).not.toContain(first);
});
