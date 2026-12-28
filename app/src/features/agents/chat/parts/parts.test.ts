import type { Quote, QuoteSource } from "../../quotes/quote";
import { type DraftParts, partsOf, partTasks, useParts } from "./parts";

const KEY = "devbox.agentParts";
const image = (id: string) => ({ id, name: `${id}.png`, mime: "image/png", size: 5 });
const quote = (id: string, source: QuoteSource = { kind: "terminal", title: "build" }): Quote => ({
  id,
  source,
  text: `글 ${id}`,
  masked: 0,
  note: "",
  atMs: 1,
});
const parts = (over: Partial<DraftParts>): DraftParts => ({ images: [], pending: [], quotes: [], ...over });
const add =
  (...ids: string[]) =>
  (now: DraftParts) => ({ ...now, quotes: [...now.quotes, ...ids.map((id) => quote(id))] });
const ids = (task: string, store = partsOf) => store(task).quotes.map(({ id }) => id);
const stored = () => JSON.parse(localStorage.getItem(KEY) ?? "null");

/** The store of another window on the same storage. */
async function otherWindow() {
  vi.resetModules();
  return import("./parts");
}
/** What another window did to the storage is told to this one. */
function told(before: unknown, after: unknown) {
  const event = { key: KEY, oldValue: JSON.stringify(before), newValue: JSON.stringify(after) };
  window.dispatchEvent(new StorageEvent("storage", { ...event, storageArea: localStorage }));
}

beforeEach(() => {
  localStorage.clear();
  useParts.setState({ parts: {} });
});

test("what is beside a draft is stored, and nothing is left of a task without any", () => {
  const { change } = useParts.getState();
  change("a", (now) => ({ ...now, images: [image("i")], pending: [{ id: "p", name: "p.png" }] }));
  change("a", add("q"));
  change("b", add("r"));
  const a = parts({ images: [image("i")], pending: [{ id: "p", name: "p.png" }], quotes: [quote("q")] });
  expect(partsOf("a")).toEqual(a);
  expect(stored()).toEqual({ a, b: parts({ quotes: [quote("r")] }) });
  change("a", () => parts({}));
  expect(partsOf("a")).toEqual(parts({}));
  expect(Object.keys(stored())).toEqual(["b"]);
});

test("a change that changes nothing writes nothing", () => {
  useParts.getState().change("a", add("q"));
  const before = useParts.getState().parts;
  const write = vi.spyOn(Storage.prototype, "setItem");
  useParts.getState().change("a", (now) => now);
  useParts.getState().sent("a", { images: [], quotes: ["none"] });
  expect(write).not.toHaveBeenCalled();
  expect(useParts.getState().parts).toBe(before);
});

test("two_windows_write_the_same_task", async () => {
  useParts.getState().change("a", add("here"));
  const popout = await otherWindow();
  // No `storage` event has come yet in either window.
  popout.useParts.getState().change("a", add("there"));
  useParts.getState().change("a", add("again"));
  expect(ids("a")).toEqual(["here", "there", "again"]);
  expect(stored().a.quotes).toHaveLength(3);
  // What one window sent does not take away what the other added, and does not come back from it.
  popout.useParts.getState().sent("a", { images: [], quotes: ["here", "there"] });
  expect(ids("a", popout.partsOf)).toEqual(["again"]);
  useParts.getState().change("a", add("last"));
  expect(ids("a")).toEqual(["again", "last"]);
});

test("a change leaves the other tasks as another window wrote them", async () => {
  useParts.getState().change("a", add("old"));
  const popout = await otherWindow();
  useParts.getState().change("a", add("new"));
  popout.useParts.getState().change("b", add("mine"));
  expect(stored().a.quotes).toHaveLength(2);
  expect(stored().b.quotes).toHaveLength(1);
});

test("a window follows the other one only from what it held itself", () => {
  const { change } = useParts.getState();
  change("same", add("1"));
  change("own", add("1"));
  const before = { same: stored().same, own: parts({ quotes: [quote("0")] }) };
  const after = {
    same: parts({ quotes: [quote("1"), quote("2")] }),
    own: parts({}),
    fresh: parts({ images: [image("i")] }),
  };
  const write = vi.spyOn(Storage.prototype, "setItem");
  told(before, after);
  expect(ids("same")).toEqual(["1", "2"]);
  expect(ids("own")).toEqual(["1"]);
  expect(partsOf("fresh").images).toEqual([image("i")]);
  told({ same: after.same }, {});
  expect(partsOf("same")).toEqual(parts({}));
  expect(write).not.toHaveBeenCalled();
});

test("what_was_added_meanwhile_stays", () => {
  const { change, sent } = useParts.getState();
  change("a", (now) => add("1", "2")({ ...now, images: [image("i")] }));
  // On its way: both quotes and the image.
  change("a", add("3"));
  sent("a", { images: ["i"], quotes: ["1", "2"] });
  expect(partsOf("a")).toEqual(parts({ quotes: [quote("3")] }));
  expect(stored()).toEqual({ a: partsOf("a") });
});

test("what the storage does not take stays in this window, also after the next change", () => {
  useParts.getState().change("a", add("1"));
  const full = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("full");
  });
  useParts.getState().change("a", add("2"));
  expect(ids("a")).toEqual(["1", "2"]);
  full.mockRestore();
  useParts.getState().change("a", add("3"));
  expect(ids("a")).toEqual(["1", "2", "3"]);
  expect(stored().a).toEqual(partsOf("a"));
});

test("a storage that cannot be read is no parts, and they are kept in memory", async () => {
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
    throw new Error("blocked");
  });
  const blocked = await otherWindow();
  expect(blocked.useParts.getState().parts).toEqual({});
  blocked.useParts.getState().change("a", add("1"));
  blocked.useParts.getState().change("a", add("2"));
  expect(ids("a", blocked.partsOf)).toEqual(["1", "2"]);
});

test.each(["{", "null", "[]", "5", '"a"', '{"a":5,"b":null,"c":[]}', '{"a":{"images":{},"quotes":"x"}}'])(
  "a stored value of another shape is none: %s",
  async (value) => {
    localStorage.setItem(KEY, value);
    const { useParts, partsOf } = await otherWindow();
    expect(useParts.getState().parts).toEqual({});
    useParts.getState().change("a", add("1"));
    expect(ids("a", partsOf)).toEqual(["1"]);
    expect(Object.keys(stored())).toEqual(["a"]);
  },
);

test("of a list only what has its shape is read", async () => {
  const sources: QuoteSource[] = [
    { kind: "file", path: "메모.txt" },
    { kind: "file", path: "a", from: 1, to: 2, task: "t" },
    { kind: "diff", path: "a", side: "old", from: 1, to: 2, task: "t" },
    { kind: "turn", path: "a", turn: "1", task: "t" },
    { kind: "note", root: "/n", path: "a", from: 1, to: 2 },
    { kind: "terminal", title: "" },
    { kind: "log", title: "web" },
  ];
  const good: Quote[] = sources.map((source, at) => quote(`${at}`, source));
  good.push({ ...quote("all"), hash: "0", changed: "gone" });
  const bad = [
    null,
    { ...quote("x"), text: undefined },
    { ...quote("x"), masked: "1" },
    { ...quote("x"), hash: 1 },
    { ...quote("x"), changed: "new" },
    { ...quote("x"), source: null },
    { ...quote("x"), source: { kind: "web", title: "a" } },
    { ...quote("x"), source: { kind: "file", path: "a", from: "1" } },
    { ...quote("x"), source: { kind: "diff", path: "a", side: "both", from: 1, to: 2, task: "t" } },
    { ...quote("x"), source: { kind: "note", path: "a", from: 1, to: 2 } },
  ];
  const images = [image("i"), { ...image("j"), size: "5" }];
  const pending = [{ id: "p", name: "p" }, { id: "q" }];
  localStorage.setItem(KEY, JSON.stringify({ a: { images, pending, quotes: [...bad, ...good] } }));
  const { partsOf } = await otherWindow();
  expect(partsOf("a")).toEqual({ images: [image("i")], pending: [{ id: "p", name: "p" }], quotes: good });
});

test("nothing is left of tasks whose records were deleted, and nothing late comes back", async () => {
  for (const task of ["gone", "gone2", "stays"]) useParts.getState().change(task, add(task));
  const popout = await otherWindow();
  popout.useParts.getState().change("only there", add("x"));
  expect(new Set(partTasks())).toEqual(new Set(["gone", "gone2", "stays", "only there"]));
  useParts.getState().forget(["gone", "gone2", "only there"]);
  useParts.getState().change("gone", add("late"));
  expect(partTasks()).toEqual(["stays", "stays"]);
  expect(Object.keys(stored())).toEqual(["stays"]);
  expect(partsOf("gone")).toEqual(parts({}));
});

test("an unsaved comment survives a competing edit without overwriting it", async () => {
  const { change } = useParts.getState();
  change("conflict", add("q"));
  const other = await otherWindow();
  const edit = (note: string) => (now: DraftParts) => ({ ...now, quotes: [{ ...quote("q"), note, edit: note }] });
  vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new Error("full");
  });
  change("conflict", edit("여기"));
  other.useParts.getState().change("conflict", edit("저기"));
  change("conflict", (now) => now);
  expect(partsOf("conflict").quotes[0]?.note).toBe("여기");
  expect(stored().conflict.quotes[0].note).toBe("저기");
  expect(useParts.getState().conflicts.conflict).toBe(true);

  const another = { ...quote("another"), note: "새 의견" };
  other.useParts.getState().change("conflict", (now) => ({ ...now, quotes: [...now.quotes, another] }));
  useParts.getState().resolve("conflict", true);
  expect(useParts.getState().conflicts.conflict).toBe("again");
  expect(stored().conflict.quotes).toEqual([{ ...quote("q"), note: "저기", edit: "저기" }, another]);
  useParts.getState().resolve("conflict", true);
  expect(useParts.getState().conflicts.conflict).toBe(false);
  expect(stored().conflict.quotes).toEqual([{ ...quote("q"), note: "여기", edit: "여기" }, another]);
});

test("a validation read retries an unsaved comment and removal", () => {
  const { change } = useParts.getState();
  change("local", add("keep", "remove"));
  vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new Error("full");
  });
  const edited = { ...quote("keep"), note: "의견", edit: "new" };
  change("local", (now) => ({ ...now, quotes: [edited] }));
  change("local", (now) => now);
  expect(partsOf("local").quotes).toEqual([edited]);
  expect(stored().local.quotes).toEqual([edited]);
});

test("after a failed write only unsaved additions join the other window's current task", async () => {
  const { change, sent } = useParts.getState();
  change("a", add("first"));
  const popout = await otherWindow();
  const before = stored();
  vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new Error("full");
  });
  change("a", add("second"));
  popout.useParts.getState().sent("a", { images: [], quotes: ["first"] });
  popout.useParts.getState().change("a", add("third"));
  told(before, stored());
  sent("a", { images: [], quotes: ["second"] });
  expect(ids("a")).toEqual(["third"]);
  expect(stored().a).toEqual(partsOf("a"));
});

test("an unsaved addition survives alongside new shared parts, without reviving sent ones", async () => {
  const { change } = useParts.getState();
  change("a", (now) => ({ ...now, images: [image("sent")] }));
  const popout = await otherWindow();
  vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new Error("full");
  });
  change("a", (now) => ({ ...now, images: [...now.images, image("mine")], pending: [{ id: "p", name: "p" }] }));
  popout.useParts.getState().change("a", () => parts({ images: [image("theirs")] }));
  change("a", add("last"));
  expect(stored().a).toEqual(
    parts({
      images: [image("theirs"), image("mine")],
      pending: [{ id: "p", name: "p" }],
      quotes: [quote("last")],
    }),
  );
});

test("reviewed recovery merges a child result once even with different quote IDs", async () => {
  const other = await otherWindow();
  const q = quote("mine", { kind: "child", number: 1, title: "검토" });
  const fail = vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new Error("quota");
  });
  useParts.getState().change("recover", () => parts({ quotes: [q] }));
  fail.mockRestore();
  const saved = { ...q, id: "theirs", note: "메모" };
  other.useParts.getState().change("recover", () => parts({ quotes: [saved] }));
  useParts.getState().change("recover", (now) => now);
  expect(partsOf("recover").quotes).toEqual([saved]);
});

test("an edit waiting for the lock keeps its original base across keystrokes", async () => {
  const task = "editing";
  const { change } = useParts.getState();
  change(task, add("same", "gone"));
  const before = stored();
  const b = await otherWindow();
  const peer = { ...quote("same"), note: "저장한 의견", edit: "other" };
  const write = Storage.prototype.setItem;
  vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(function (this: Storage, key, value) {
    for (const note of ["이", "이 창"]) b.useParts.getState().change(task, { quote: b.partsOf(task).quotes[0]!, note });
    write.call(this, key, value);
  });
  change(task, (now) => ({ ...now, quotes: [peer, quote("new")] }));
  await navigator.locks.request("devbox.agentDrafts", () => {});
  told(before, stored());
  expect(b.useParts.getState().conflicts[task]).toBe(true);
  expect(b.partsOf(task).quotes[0]?.note).toBe("이 창");
  expect(stored()[task].quotes).toEqual([peer, quote("new")]);
  b.useParts.getState().resolve(task, true);
  expect(stored()[task].quotes).toEqual([{ ...quote("same"), note: "이 창", edit: expect.any(String) }, quote("new")]);
});

test("a row still displaying the previous revision cannot replace an already delivered edit", async () => {
  const task = "rendering";
  const { change, resolve } = useParts.getState();
  change(task, add("same"));
  const seen = partsOf(task).quotes[0]!;
  const before = stored();
  const b = await otherWindow();
  b.useParts.getState().change(task, { quote: seen, note: "이미 저장됨" });
  told(before, stored());
  expect(partsOf(task).quotes[0]?.note).toBe("이미 저장됨");
  change(task, { quote: seen, note: "편집 중" });
  expect(useParts.getState().conflicts[task]).toBe(true);
  expect(partsOf(task).quotes[0]?.note).toBe("편집 중");
  expect(stored()[task].quotes[0].note).toBe("이미 저장됨");
  resolve(task, false);
  expect(partsOf(task).quotes).toEqual(b.partsOf(task).quotes);
});

test("edits of different comments before the storage event merge without a prompt", async () => {
  const task = "distinct";
  const { change } = useParts.getState();
  change(task, add("first", "second"));
  const b = await otherWindow();
  change(task, { quote: partsOf(task).quotes[0]!, note: "가" });
  b.useParts.getState().change(task, { quote: b.partsOf(task).quotes[1]!, note: "나" });
  expect(b.useParts.getState().conflicts[task]).toBeFalsy();
  expect(b.partsOf(task).quotes.map((q) => q.note)).toEqual(["가", "나"]);
  expect(stored()[task].quotes).toEqual(b.partsOf(task).quotes);
});

test("two presses waiting for the lock cannot approve a revision that neither saw", async () => {
  const task = "choices";
  const { change, resolve } = useParts.getState();
  change(task, add("same"));
  const b = await otherWindow();
  const seen = partsOf(task).quotes[0]!;
  b.useParts.getState().change(task, { quote: seen, note: "처음 저장한 의견" });
  change(task, { quote: seen, note: "여기" });
  b.useParts.getState().change(task, { quote: b.partsOf(task).quotes[0]!, note: "새로 저장한 의견" });
  await navigator.locks.request("devbox.agentDrafts", () => {
    resolve(task, true);
    resolve(task, true);
  });
  await navigator.locks.request("devbox.agentDrafts", () => {});
  expect(stored()[task].quotes[0].note).toBe("새로 저장한 의견");
  expect(useParts.getState().conflicts[task]).toBe("again");
  await navigator.locks.request("devbox.agentDrafts", () => {
    resolve(task, false);
    change(task, { quote: partsOf(task).quotes[0]!, note: "그 뒤에 쓴 말" });
  });
  await navigator.locks.request("devbox.agentDrafts", () => {});
  expect(partsOf(task).quotes[0]?.note).toBe("그 뒤에 쓴 말");
  resolve(task, false);
  expect(partsOf(task).quotes[0]?.note).toBe("새로 저장한 의견");
});
