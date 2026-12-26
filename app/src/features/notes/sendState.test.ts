import { describe, expect, test } from "vitest";
import type { InsertPlace } from "../../rpc/gen/rpc";
import { RPC_ERROR_CODES } from "../../rpc/gen/rpc";
import {
  agreed,
  canSend,
  NOWHERE,
  notWritten,
  opened,
  requestOf,
  type Seen,
  type SendEvent,
  type SendState,
  sameSeen,
  stepOf,
} from "./sendState";

const rev = (hash: string) => ({ hash, size: 1, mtimeNs: "1", ino: "1" });
const fresh = (title: string): InsertPlace => ({ kind: "new", folder: "운영", title, template: null });
const note = (path: string): InsertPlace => ({ kind: "existing", path });
const OLD = note("운영/장애 기록.md");
const seenAt = (place: InsertPlace, text = "가린 글", more: Partial<Seen> = {}): Seen => ({
  place,
  vault: "vault-a",
  text,
  path: "운영/장애 기록.md",
  rev: place.kind === "existing" ? rev("a") : null,
  masked: 0,
  ...more,
});
const run = (state: SendState, ...events: SendEvent[]) => events.reduce(stepOf, state);
/** The window right after its first answer. */
const shown = (place = OLD, more: Partial<Seen> = {}) =>
  run(opened(place), { type: "seen", seen: seenAt(place, "가린 글", more) });
const ID = "0123456789abcdef0123456789abcdef";
const sending = (state = shown()) => run(state, { type: "send", asked: requestOf(state.seen!, ID) });

describe("each row of the table", () => {
  test("opened: nothing is shown or sent before the daemon answered", () => {
    const state = opened(OLD);
    expect(state).toEqual({ step: "looking", place: OLD, text: "" });
    expect(canSend(state)).toBe(false);
    expect(shown()).toMatchObject({ step: "ready", text: "가린 글", seen: { path: "운영/장애 기록.md" } });
    expect(canSend(shown())).toBe(true);
  });

  test("the first preview failed: the reason stands and nothing can be sent", () => {
    const state = run(opened(OLD), { type: "unseen", problem: { code: "secrets_locked" } });
    expect(state).toMatchObject({ step: "ready", text: "", problem: { code: "secrets_locked" } });
    expect(canSend(state)).toBe(false);
    expect(run(state, { type: "look" })).toMatchObject({ step: "looking", problem: undefined });
  });

  test("another place: the text stays as it is and the place has to be answered first", () => {
    const written = run(shown(OLD, { masked: 2 }), { type: "text", text: "고친 글" });
    const next = note("다른.md");
    const state = run(written, { type: "place", place: next });
    expect(state).toMatchObject({ step: "looking", text: "고친 글" });
    expect(canSend(state)).toBe(false);
    const answered = run(state, { type: "seen", seen: seenAt(next, "고친 글") });
    // What was masked at first stays masked.
    expect(answered).toMatchObject({ step: "ready", text: "고친 글", seen: { place: next, masked: 2 } });
    expect(canSend(answered)).toBe(true);
    expect(agreed(answered)).toBe(true);
  });

  test("a place whose preview failed cannot be sent to, also when the former one could", () => {
    const state = run(
      shown(),
      { type: "place", place: note("다른.md") },
      { type: "unseen", problem: { code: "notes.not_found" } },
    );
    expect(state.step).toBe("ready");
    expect(canSend(state)).toBe(false);
    // Back at the first one: its answer is of before.
    expect(canSend(run(state, { type: "place", place: OLD }))).toBe(false);
  });

  test("no note chosen and a title that cannot be one are nothing to look up", () => {
    for (const place of [NOWHERE, fresh(""), fresh(" ")]) {
      const state = run(shown(), { type: "place", place });
      expect(state.step).toBe("ready");
      expect(canSend(state)).toBe(false);
    }
    expect(canSend(run(shown(), { type: "text", text: " \n" }))).toBe(false);
  });

  test("[넣기] on what is shown sends exactly that", () => {
    expect(agreed(shown())).toBe(true);
    const state = sending();
    expect(state).toMatchObject({
      step: "sending",
      asked: {
        target: { kind: "existing", path: "운영/장애 기록.md", rev: rev("a") },
        text: "가린 글",
        operationId: ID,
        vault: "vault-a",
        checkOnly: false,
      },
    });
    expect(canSend(state)).toBe(false);
    const made = { ...fresh("장애"), template: "장애 기록" };
    expect(requestOf(seenAt(made), ID).target).toEqual(made);
  });

  test("[넣기] after a change asks for a preview first, and goes on only when that says the same", () => {
    const state = run(shown(), { type: "text", text: "고친 글\n\n" });
    expect(agreed(state)).toBe(false);
    expect(canSend(state)).toBe(true);
    expect(run(state, { type: "check" }).step).toBe("sending");
    expect(run(state, { type: "check" }).asked).toBeUndefined();
    const before = { ...state.seen!, text: state.text };
    // Blank lines at the end are not compared: the daemon takes them away.
    expect(sameSeen(before, seenAt(OLD, "고친 글"))).toBe(true);
    expect(sameSeen(before, seenAt(OLD, "고친 [REDACTED]"))).toBe(false);
    expect(sameSeen(before, seenAt(OLD, "고친 글", { path: "운영/장애 기록 2.md" }))).toBe(false);
    expect(sameSeen(before, seenAt(OLD, "고친 글", { rev: rev("b") }))).toBe(false);
    // A file written again with the same bytes is the same.
    expect(sameSeen(before, seenAt(OLD, "고친 글", { rev: { ...rev("a"), mtimeNs: "2" } }))).toBe(true);
    const differs = run(
      state,
      { type: "check" },
      { type: "differs", seen: seenAt(OLD, "고친 [REDACTED]", { masked: 1 }) },
    );
    expect(differs).toMatchObject({ step: "ready", text: "고친 [REDACTED]", problem: { code: "changed" } });
    expect(differs.seen?.masked).toBe(1);
    expect(agreed(differs)).toBe(true);
  });

  test("written: the window is done", () => {
    expect(run(sending(), { type: "done" }).step).toBe("done");
  });

  test("surely not written: text and place stay, and the place is looked at again", () => {
    const edited = run(shown(), { type: "text", text: "고친 글" });
    const state = run(sending(edited), { type: "failed", problem: { code: "notes.insert_target_changed" } });
    expect(state).toMatchObject({ step: "looking", text: "고친 글", place: OLD, asked: undefined });
    expect(state.problem?.code).toBe("notes.insert_target_changed");
    const answered = run(state, { type: "seen", seen: seenAt(OLD, "고친 글", { rev: rev("b") }) });
    // The reason stays readable beside the new version.
    expect(answered).toMatchObject({ step: "ready", problem: { code: "notes.insert_target_changed" } });
    expect(requestOf(answered.seen!, ID).target).toMatchObject({ rev: rev("b") });
  });

  test("an answer that was lost or is not known: the request is kept as it is", () => {
    for (const code of ["connection_lost", "notes.append_uncertain", "internal", "notes.a_code_of_tomorrow"]) {
      const before = sending();
      const state = run(before, { type: "failed", problem: { code } });
      expect(state, code).toMatchObject({ step: "unsure", text: "가린 글" });
      expect(state.asked, code).toBe(before.asked);
      expect(canSend(state), code).toBe(false);
    }
  });
});

test("asked again, `busy` and `disabled` say nothing: both come before the receipt is read", () => {
  const unsure = run(sending(), { type: "failed", problem: { code: "connection_lost" } });
  for (const code of ["notes.busy", "notes.disabled", "notes.append_uncertain", "connection_lost"]) {
    const state = run(unsure, { type: "failed", problem: { code } });
    expect(state, code).toMatchObject({ step: "unsure", problem: { code } });
    expect(state.asked, code).toBe(unsure.asked);
  }
  expect(run(unsure, { type: "failed", problem: { code: "notes.open_unsaved" } })).toMatchObject({
    step: "looking",
    asked: undefined,
  });
  // Not asked before, they are an answer.
  for (const code of ["notes.busy", "notes.disabled"])
    expect(run(sending(), { type: "failed", problem: { code } }).step, code).toBe("looking");
});

test("[다시 작성] gives the fields back and keeps the version that was shown", () => {
  const unsure = run(sending(), { type: "failed", problem: { code: "connection_lost" } });
  const state = run(unsure, { type: "rewrite" });
  expect(state).toMatchObject({ step: "ready", text: "가린 글", asked: undefined, problem: undefined });
  // Had the lost request been written, the daemon refuses this one for the note that changed.
  expect(state.seen?.rev).toEqual(rev("a"));
  expect(canSend(state)).toBe(true);
  // A new note has no version: what the lost request made is seen only by its path.
  const made = run(sending(shown(fresh("장애"))), { type: "failed", problem: { code: "connection_lost" } });
  expect(run(made, { type: "rewrite" })).toMatchObject({ step: "looking", text: "가린 글", asked: undefined });
});

test("only the listed codes mean that nothing was written", () => {
  const listed = [
    "secrets_locked",
    "notes.insert_target_changed",
    "notes.insert_has_secret",
    "notes.insert_title_has_secret",
    "notes.insert_vault_changed",
    "notes.not_found",
    "notes.exists",
    "notes.not_writable",
    "notes.open_unsaved",
    "notes.busy",
    "notes.too_large",
    "notes.invalid_input",
    "notes.invalid_name",
    "notes.invalid_template",
    "notes.out_of_vault",
    "notes.conflict",
    "notes.disabled",
    "notes.through_link",
  ];
  expect(RPC_ERROR_CODES.filter(notWritten).sort()).toEqual([...listed].sort());
  expect(notWritten("connection_lost")).toBe(false);
});

test("after a daemon change a lost operation remains available only for lookup", () => {
  const original = sending();
  const lost = run(original, { type: "failed", problem: { code: "connection_lost" } });
  const reset = run(lost, { type: "reset" });
  expect(reset.asked).toBe(original.asked);
  expect(reset.detached).toBe(true);
  for (const state of [run(reset, { type: "rewrite" }), run(shown(), { type: "reset" })]) {
    expect(state.place).toEqual(NOWHERE);
    expect(state.asked).toBeUndefined();
    expect(canSend(state)).toBe(false);
    expect(state.text).toBe("가린 글");
    expect(
      canSend(run(state, { type: "place", place: OLD }, { type: "seen", seen: seenAt(OLD, "ok", { vault: "b" }) })),
    ).toBe(true);
  }
});
