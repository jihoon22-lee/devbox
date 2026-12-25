import { type RpcClient, RpcError } from "../../../rpc/client";
import type { MaskedText } from "../../../rpc/gen/rpc";
import { partsOf, useParts } from "../chat/parts/parts";
import { draftOf, useDrafts } from "../detail/drafts";
import { INPUT_BYTES, MASK_BYTES, QUOTES } from "../limits";
import { chatTask, task } from "../test-fixtures";
import { addQuote } from "./addQuote";
import { bytesOf, hashOf, type QuoteSource } from "./quote";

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

test("a quote is stored masked, with the hash of what was picked", async () => {
  const { client } = daemon();
  const raw = `a\nkey = ${SECRET}`;
  expect(await addQuote(client, chatTask("a"), { source: diff, raw })).toBe("added");
  const [quote] = partsOf("a").quotes;
  expect(quote).toEqual({
    id: expect.any(String),
    source: diff,
    text: "a\nkey = [REDACTED]",
    masked: 1,
    hash: await hashOf(raw),
    note: "",
    atMs: expect.any(Number),
  });
  expect(kept()).not.toContain(SECRET);
  expect(kept()).toContain("[REDACTED]");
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
  const adding = addQuote(client, chatTask("deleted"), { source: diff, raw: "글" });
  useParts.getState().forget(["deleted"]);
  go();
  expect(await adding).toBe("closed");
  expect(localStorage.getItem("devbox.agentParts") ?? "").not.toContain("deleted");
});

test("a quote without a text is not made", async () => {
  const { client } = daemon();
  expect(await addQuote(client, chatTask("a"), { source: diff, raw: "\n " })).toBe("failed");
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
