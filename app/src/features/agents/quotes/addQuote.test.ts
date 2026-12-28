import { type RpcClient, RpcError } from "../../../rpc/client";
import type { MaskedText } from "../../../rpc/gen/rpc";
import { partsOf, useParts } from "../chat/parts/parts";
import { draftOf, useDrafts } from "../detail/drafts";
import { INPUT_BYTES, MASK_BYTES, QUOTES } from "../limits";
import { chatTask, task } from "../test-fixtures";
import { addQuote } from "./addQuote";
import { bytesOf, hashOf, instructionOf, type QuoteSource, terminalText } from "./quote";

const SECRET = "owned-secret-value";
const diff: QuoteSource = { kind: "diff", path: "src/a.rs", side: "new", from: 10, to: 11, task: "a" };
const build: QuoteSource = { kind: "terminal", title: "build" };

/** A daemon that knows one secret. `state.fail`: what it answers instead. */
function daemon() {
  const state: { fail?: RpcError; wait?: Promise<void> } = {};
  const call = vi.fn(async (method: string, { text }: { text: string }): Promise<MaskedText> => {
    expect(method).toBe("secrets.mask");
    await state.wait;
    if (state.fail) throw state.fail;
    return { text: text.replaceAll(SECRET, "[REDACTED]"), count: text.split(SECRET).length - 1 };
  });
  return { state, call, client: { call } as unknown as RpcClient };
}
/** All that this window keeps. */
const kept = () => JSON.stringify([{ ...localStorage }, useParts.getState().parts, useDrafts.getState().text]);

beforeEach(() => {
  localStorage.clear();
  useParts.setState({ parts: {} });
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
});

test("a temporary read failure cannot bypass the latest shared draft's byte limit", async () => {
  const { client } = daemon();
  const key = "devbox.agentDrafts";
  const shared = JSON.stringify({ state: { text: { a: "a".repeat(INPUT_BYTES) } }, version: 0 });
  localStorage.setItem(key, shared);
  const read = Storage.prototype.getItem;
  let blocked = true;
  const fault = vi.spyOn(Storage.prototype, "getItem").mockImplementation(function (this: Storage, name) {
    if (name === key && blocked) {
      blocked = false;
      throw new Error("read failed");
    }
    return read.call(this, name);
  });
  try {
    expect(await addQuote(client, chatTask("a"), { source: build, raw: "내용" })).toBe("storage");
  } finally {
    fault.mockRestore();
  }
  expect(await addQuote(client, chatTask("a"), { source: build, raw: "내용" })).toBe("tooLong");
  expect(partsOf("a").quotes).toHaveLength(0);
  expect(localStorage.getItem(key)).toBe(shared);
});

test("a masked quote cannot be compared with the original", async () => {
  const { client } = daemon();
  const raw = `a\nkey = ${SECRET}`;
  expect(await addQuote(client, chatTask("a"), { source: diff, raw })).toBe("added");
  const [quote] = partsOf("a").quotes;
  expect(quote).toEqual({
    id: expect.any(String),
    source: diff,
    text: "a\nkey = [REDACTED]",
    masked: 1,
    changed: "unknown",
    note: "",
    atMs: expect.any(Number),
  });
  expect(kept()).not.toContain(SECRET);
  expect(kept()).toContain("[REDACTED]");
  expect(kept()).not.toContain(await hashOf(raw));
});

test("a stored value in a removed terminal title leaves no hash in storage", async () => {
  const { call, client } = daemon();
  const raw = `ok\x1b]0;${SECRET}\x07`;
  call.mockImplementationOnce(async (_, { text }) => ({
    text: text.replace(raw, "ok[REDACTED]"),
    count: 1,
  }));
  expect(await addQuote(client, chatTask("a"), { source: diff, raw })).toBe("added");
  const stored = JSON.parse(localStorage.getItem("devbox.agentParts")!);
  const quote = stored.a.quotes[0];
  expect(quote).toMatchObject({ text: "ok[REDACTED]", masked: 1, changed: "unknown" });
  expect(quote).not.toHaveProperty("hash");
});

test("only what can be read again has a hash", async () => {
  const { client } = daemon();
  const sources: [QuoteSource, boolean][] = [
    [{ kind: "file", path: "a.rs", from: 1, to: 1, task: "a" }, true],
    [{ kind: "note", root: "/n", path: "a.md", from: 1, to: 1 }, true],
    [{ ...diff, side: "old" }, false],
    [{ kind: "file", path: "메모.txt" }, false],
    [{ kind: "turn", path: "a.rs", turn: "1", task: "a" }, false],
    [build, false],
  ];
  for (const [source] of sources) await addQuote(client, chatTask("a"), { source, raw: "글" });
  expect(partsOf("a").quotes.map(({ hash }) => hash !== undefined)).toEqual(sources.map(([, has]) => has));
});

test.each([
  ["locked", "secrets_locked"],
  ["failed", "secrets.key_mismatch"],
  ["failed", "secrets.invalid_input"],
  ["failed", "connection_lost"],
  ["failed", "internal"],
] as const)("a_secret_never_reaches_the_draft: %s after %s", async (answer, code) => {
  const { state, client } = daemon();
  await addQuote(client, chatTask("a"), { source: diff, raw: "먼저" });
  useDrafts.getState().set("a", "쓰던 글");
  useDrafts.getState().set("c", "쓰던 글");
  const before = kept();
  state.fail = new RpcError(code);
  for (const source of [diff, build]) {
    for (const target of [chatTask("a"), task("c")])
      expect(await addQuote(client, target, { source, raw: `고른 글 ${SECRET}` })).toBe(answer);
  }
  expect(kept()).toBe(before);
});

test("a text whose hash cannot be made is not quoted", async () => {
  const { client } = daemon();
  vi.spyOn(crypto.subtle, "digest").mockRejectedValue(new Error("none"));
  expect(await addQuote(client, chatTask("a"), { source: diff, raw: "글" })).toBe("failed");
  expect(partsOf("a").quotes).toEqual([]);
});

test("a title can hold a typed command, so it is masked as well", async () => {
  const { state, client } = daemon();
  const source: QuoteSource = { kind: "terminal", title: `TOKEN=${SECRET} ./run` };
  await addQuote(client, chatTask("a"), { source, raw: "글" });
  await addQuote(client, task("c"), { source, raw: "글" });
  await addQuote(client, chatTask("a"), { source: { ...source, kind: "log" }, masked: { text: "줄", count: 2 } });
  expect(partsOf("a").quotes).toMatchObject([
    { source: { title: "TOKEN=[REDACTED] ./run" }, masked: 1 },
    { source: { title: "TOKEN=[REDACTED] ./run" }, masked: 3 },
  ]);
  expect(kept()).not.toContain(SECRET);
  state.fail = new RpcError("secrets_locked");
  const before = kept();
  expect(await addQuote(client, chatTask("a"), { source, masked: { text: "줄", count: 0 } })).toBe("locked");
  expect(kept()).toBe(before);
});

test("a text that is masked already is not sent again and has no hash", async () => {
  const { call, client } = daemon();
  const masked = { text: "[REDACTED] 줄", count: 1 };
  expect(await addQuote(client, chatTask("a"), { source: { kind: "log", title: "web" }, masked })).toBe("added");
  expect(call.mock.calls).toEqual([["secrets.mask", { text: "web" }]]);
  expect(partsOf("a").quotes[0]).toMatchObject({ text: "[REDACTED] 줄", masked: 1 });
  expect(partsOf("a").quotes[0]).not.toHaveProperty("hash");
});

test("the twenty-first quote is one too many, also when several come at once", async () => {
  const { client } = daemon();
  const many = Array.from({ length: QUOTES + 1 }, (_, at) =>
    addQuote(client, chatTask("a"), { source: diff, raw: `${at}` }),
  );
  const answers = await Promise.all(many);
  expect(answers.filter((answer) => answer === "added")).toHaveLength(QUOTES);
  expect(answers.filter((answer) => answer === "full")).toHaveLength(1);
  expect(partsOf("a").quotes).toHaveLength(QUOTES);
  expect(await addQuote(client, chatTask("b"), { source: diff, raw: "글" })).toBe("added");
});

test("text and quotes together stay inside one instruction", async () => {
  const { client } = daemon();
  const own = "가".repeat(1000);
  useDrafts.getState().set("a", own);
  const empty = { id: "1", source: build, text: "", masked: 0, note: "", atMs: 1 };
  const room = INPUT_BYTES - bytesOf(own, [empty]);
  expect(await addQuote(client, chatTask("a"), { source: build, raw: "a".repeat(room + 1) })).toBe("tooLong");
  expect(partsOf("a").quotes).toEqual([]);
  expect(await addQuote(client, chatTask("a"), { source: build, raw: "a".repeat(room) })).toBe("added");
  expect(bytesOf(own, partsOf("a").quotes)).toBe(INPUT_BYTES);
  expect(await addQuote(client, chatTask("a"), { source: build, raw: "b" })).toBe("tooLong");
  expect(partsOf("a").quotes).toHaveLength(1);
});

test("what is written while the text is masked counts too", async () => {
  const { state, client } = daemon();
  let go = () => {};
  state.wait = new Promise((resolve) => {
    go = resolve;
  });
  const adding = addQuote(client, chatTask("a"), { source: build, raw: "a".repeat(INPUT_BYTES - 1000) });
  useDrafts.getState().set("a", "b".repeat(2000));
  go();
  expect(await adding).toBe("tooLong");
  expect(draftOf("a").text).toBe("b".repeat(2000));
});

test("a text longer than one question takes is not sent to the daemon", async () => {
  const { call, client } = daemon();
  // In bytes: a frame that is too large would end the connection.
  const raw = "가".repeat(MASK_BYTES / 3 + 1);
  expect(await addQuote(client, chatTask("a"), { source: build, raw })).toBe("tooLong");
  const source: QuoteSource = { kind: "terminal", title: raw };
  expect(await addQuote(client, chatTask("a"), { source, raw: "글" })).toBe("tooLong");
  expect(call).not.toHaveBeenCalled();
});

test("a closed task takes nothing", async () => {
  const { call, client } = daemon();
  for (const target of [chatTask("a", "closed"), task("a", "closed")])
    expect(await addQuote(client, target, { source: diff, raw: "글" })).toBe("closed");
  expect(call).not.toHaveBeenCalled();
  expect(partsOf("a").quotes).toEqual([]);
  expect(draftOf("a").text).toBe("");
});

test("a task whose record is deleted meanwhile gets nothing", async () => {
  const { state, client } = daemon();
  let go = () => {};
  state.wait = new Promise((resolve) => {
    go = resolve;
  });
  const adding = [chatTask("deleted"), task("deleted-cli")].map((target) =>
    addQuote(client, target, { source: diff, raw: "글" }),
  );
  useParts.getState().forget(["deleted", "deleted-cli"]);
  go();
  expect(await Promise.all(adding)).toEqual(["closed", "closed"]);
  expect(localStorage.getItem("devbox.agentDrafts") ?? "").not.toContain("deleted");
  expect(localStorage.getItem("devbox.agentParts") ?? "").not.toContain("deleted");
});

test("a quote without a text is not made", async () => {
  const { client } = daemon();
  for (const target of [chatTask("a"), task("c")])
    expect(await addQuote(client, target, { source: diff, raw: "\n " })).toBe("failed");
  expect(draftOf("c").text).toBe("");
  expect(partsOf("a").quotes).toEqual([]);
});

test("a task in a terminal gets the text it always got, masked", async () => {
  const { client } = daemon();
  useDrafts.getState().set("c", "방금 쓴 지시");
  const source: QuoteSource = { ...diff, path: "old.txt", side: "old", from: 1, to: 1 };
  expect(await addQuote(client, task("c"), { source, raw: `old ${SECRET}` })).toBe("added");
  const draft = "방금 쓴 지시\n`old.txt` L1 (변경 전):\n```\nold [REDACTED]\n```\n";
  expect(draftOf("c").text).toBe(draft);
  expect(partsOf("c").quotes).toEqual([]);
  expect(await addQuote(client, task("c"), { source, raw: "a".repeat(INPUT_BYTES) })).toBe("tooLong");
  expect(draftOf("c").text).toBe(draft);
});

const draftKey = "devbox.agentDrafts";
function replaceElsewhere(text: string) {
  const state = { text: text ? { c: text } : {}, stamps: text ? { c: "other" } : {}, marks: {} };
  localStorage.setItem(draftKey, JSON.stringify({ state, version: 0 }));
}

test.each(["다른 창의 글", ""])("a CLI quote follows the shared text %j before the storage event", async (next) => {
  const { client } = daemon();
  useDrafts.getState().set("c", "처음 글");
  replaceElsewhere(next);
  expect(await addQuote(client, task("c"), { source: build, raw: SECRET })).toBe("added");
  const expected = (next ? next + "\n" : "") + terminalText(build, "[REDACTED]");
  expect(draftOf("c").text).toBe(expected);
  expect(JSON.parse(localStorage.getItem(draftKey)!).state.text.c).toBe(expected);
});

test.each([task("c"), chatTask("c")])("a quote checks the shared byte limit for $mode", async (target) => {
  const { client } = daemon();
  useDrafts.getState().set("c", "짧은 글");
  replaceElsewhere("가".repeat(Math.floor(INPUT_BYTES / 3)));
  const before = localStorage.getItem(draftKey);
  expect(await addQuote(client, target, { source: build, raw: "글" })).toBe("tooLong");
  expect(localStorage.getItem(draftKey)).toBe(before);
  expect(partsOf("c").quotes).toEqual([]);
});

test("a failed CLI quote write can be retried without a second copy", async () => {
  const { client } = daemon();
  useDrafts.getState().set("c", "보존");
  vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new Error("full");
  });
  const picked = { source: build, raw: "글" };
  expect(await addQuote(client, task("c"), picked)).toBe("storage");
  expect(draftOf("c").text).toBe("보존");
  expect(await addQuote(client, task("c"), picked)).toBe("added");
  expect(draftOf("c").text).toBe("보존\n" + terminalText(build, "글"));
});

test("a CLI quote already in storage is acknowledged once after a failed readback", async () => {
  const { client } = daemon();
  useDrafts.getState().set("c", "보존");
  const read = Storage.prototype.getItem;
  const write = Storage.prototype.setItem;
  let written = false;
  const save = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
    write.call(this, key, value);
    if (key === draftKey) written = true;
  });
  const fault = vi.spyOn(Storage.prototype, "getItem").mockImplementation(function (this: Storage, key) {
    if (written && key === draftKey) throw new Error("unconfirmed");
    return read.call(this, key);
  });
  const picked = { source: build, raw: "글" };
  try {
    expect(await addQuote(client, task("c"), picked)).toBe("storage");
  } finally {
    save.mockRestore();
    fault.mockRestore();
  }
  const saved = () => JSON.parse(localStorage.getItem(draftKey)!).state;
  const once = "보존\n" + terminalText(build, "글");
  const stamp = saved().stamps.c;
  expect(saved().text.c).toBe(once);
  expect(await addQuote(client, task("c"), picked)).toBe("added");
  expect(draftOf("c").text).toBe(once);
  expect(saved().stamps.c).toBe(stamp);
  expect(await addQuote(client, task("c"), picked)).toBe("added");
  expect(draftOf("c").text).toBe(once + terminalText(build, "글"));
  expect(saved().stamps.c).not.toBe(stamp);
});

test("a failed chat quote write leaves no duplicate on retry", async () => {
  const { client } = daemon();
  const picked = { source: build, raw: "글" };
  vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new Error("full");
  });
  expect(await addQuote(client, chatTask("c"), picked)).toBe("storage");
  expect(partsOf("c").quotes).toEqual([]);
  expect(await addQuote(client, chatTask("c"), picked)).toBe("added");
  expect(partsOf("c").quotes).toHaveLength(1);
});

test.each(["", "글\n", "글"])("a CLI draft fits exactly after %j", async (before) => {
  const { client } = daemon();
  useDrafts.getState().set("c", before);
  const start = before === "글" ? "글\n" : before;
  const raw = "a".repeat(INPUT_BYTES - bytesOf(start + terminalText(build, ""), []));
  expect(await addQuote(client, task("c"), { source: build, raw })).toBe("added");
  expect(bytesOf(draftOf("c").text, [])).toBe(INPUT_BYTES);
});

test("an exact path or note root containing a secret refuses the whole quote", async () => {
  const path = `dir/${SECRET}.txt`;
  const sources: QuoteSource[] = [
    { ...diff, path },
    { kind: "file", path, task: "a" },
    { kind: "file", path, from: 2, to: 3 },
    { kind: "turn", path, task: "a", turn: "2" },
    { kind: "note", path, root: "/notes", from: 1, to: 2 },
    { kind: "note", path: "ok.md", root: `/${SECRET}`, from: 1, to: 2 },
  ];
  const before = kept();
  for (const source of sources) {
    for (const target of [chatTask("a"), task("c")]) {
      const { call, client } = daemon();
      expect(await addQuote(client, target, { source, raw: "본문" })).toBe("path");
      expect(call).toHaveBeenCalledTimes(1);
      const request = call.mock.calls[0]![1].text;
      expect(request).toContain("본문");
      if ("path" in source) expect(request).toContain(source.path);
      if (source.kind === "note") expect(request).toContain(source.root);
      expect(kept()).toBe(before);
    }
  }
});

test("both drafts keep only masked names and the declared fields of a selection", async () => {
  const { call, client } = daemon();
  const range = { ...diff, text: SECRET };
  const terminal = { ...build, text: SECRET };
  const file = { kind: "file" as const, path: `${SECRET}.txt`, text: SECRET };
  for (const target of [chatTask("a"), task("c")]) {
    expect(await addQuote(client, target, { source: range, raw: SECRET })).toBe("added");
    expect(await addQuote(client, target, { source: file, raw: "본문" })).toBe("added");
    expect(await addQuote(client, target, { source: terminal, raw: "본문" })).toBe("added");
  }
  expect(call).toHaveBeenCalledTimes(6);
  const quotes = partsOf("a").quotes;
  expect(quotes[0]!.source).toEqual(diff);
  expect(quotes[1]!.source).toEqual({ kind: "file", path: "[REDACTED].txt" });
  expect(quotes[1]!.masked).toBe(1);
  expect(quotes[2]!.source).toEqual(build);
  for (const text of [kept(), instructionOf("글", quotes), draftOf("c").text]) {
    expect(text).not.toContain(SECRET);
    expect(text).toContain("[REDACTED].txt");
    expect(text).not.toContain(await hashOf(SECRET));
  }
});

test("a mask across fields cannot turn the body into a path or a name", async () => {
  const { client, call } = daemon();
  call.mockResolvedValueOnce({ text: "[REDACTED]", count: 1 });
  const before = kept();
  expect(await addQuote(client, chatTask("a"), { source: build, raw: SECRET })).toBe("failed");
  expect(kept()).toBe(before);
});

test("the whole masking request has one byte limit", async () => {
  const { client, call } = daemon();
  const source: QuoteSource = { kind: "note", root: "n".repeat(MASK_BYTES - 4), path: "a.md", from: 1, to: 1 };
  expect(await addQuote(client, chatTask("a"), { source, raw: "글" })).toBe("tooLong");
  expect(call).not.toHaveBeenCalled();
});
