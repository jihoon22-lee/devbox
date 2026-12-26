import { chatReady } from "../test-fixtures";
import {
  choiceOf,
  choose,
  gone,
  lastChoice,
  parseChoices,
  rememberChoice,
  rememberStart,
  type StartChoice,
  settingsOf,
} from "./choices";
import { type StartDraft, useStartDraft } from "./startDraft";

const MODELS = [
  { value: "a", label: "A", efforts: ["low", "high"], isDefault: true },
  { value: "b", label: "B", efforts: ["low"], isDefault: false },
];
const PERMISSIONS = [
  { value: "ask", label: "실행 전에 묻기", note: "" },
  { value: "all", label: "모두 허용", note: "" },
];
const ready = (over = {}) => chatReady({ models: MODELS, permissions: PERMISSIONS, ...over });
const draft = (over: Partial<StartDraft> = {}): StartDraft => ({
  requestId: "r",
  kind: "managed",
  path: "",
  projectId: null,
  profile: null,
  prompt: "",
  title: "",
  baseBranch: "",
  branch: null,
  ...over,
});

beforeEach(() => localStorage.clear());

describe("the order of the values", () => {
  test("chosen by hand, then the project's last ones, then those of a start without a project", () => {
    rememberChoice(undefined, "codex", { model: "a", permission: "ask" });
    const project = draft({ kind: "project", projectId: "p" });
    expect(choiceOf(project, "codex")).toEqual({ model: "a", permission: "ask" });
    rememberChoice("p", "codex", { model: "b" });
    // The last start there had no permission: that of another place does not fill it.
    expect(choiceOf(project, "codex")).toEqual({ model: "b" });
    rememberChoice("p", "codex", {});
    expect(choiceOf(project, "codex")).toEqual({});
    rememberChoice("p", "codex", { model: "b" });
    const chosen = { ...project, ...choose(project, "codex", { permission: "all" }) };
    expect(choiceOf(chosen, "codex")).toEqual({ model: "b", permission: "all" });
    expect(choiceOf(draft(), "codex")).toEqual({ model: "a", permission: "ask" });
  });

  test("a linked project is no start in it", () => {
    rememberChoice("p", "codex", { permission: "all" });
    for (const kind of ["managed", "directory"] as const)
      expect(choiceOf(draft({ kind, projectId: "p" }), "codex")).toEqual({});
    expect(choiceOf(draft({ kind: "worktree", projectId: "p" }), "codex")).toEqual({ permission: "all" });
  });

  test("a start in a project changes nothing for the others", () => {
    rememberChoice("p", "codex", { permission: "all" });
    expect(lastChoice(undefined, "codex")).toEqual({});
    expect(lastChoice("other", "codex")).toEqual({});
  });

  test("one tool never has the value of another", () => {
    rememberChoice(undefined, "codex", { model: "a", permission: "all" });
    const chosen = { ...draft(), ...choose(draft(), "codex", { effort: "high" }) };
    expect(choiceOf(chosen, "claude")).toEqual({});
    // A name that every object has is no tool that was remembered.
    expect(choiceOf(chosen, "constructor")).toEqual({});
    const both = { ...chosen, ...choose(chosen, "claude", { model: "b" }) };
    expect(choiceOf(both, "codex")).toEqual({ model: "a", effort: "high", permission: "all" });
    expect(choiceOf(both, "claude")).toEqual({ model: "b" });
  });

  test("the tool's own setting chosen by hand is not replaced by a last value, also after a reload", () => {
    rememberChoice(undefined, "codex", { model: "a", permission: "all" });
    const chosen = { ...draft(), ...choose(draft(), "codex", { permission: undefined }) };
    expect(choiceOf(chosen, "codex")).toEqual({ model: "a" });
    expect(choiceOf(JSON.parse(JSON.stringify(chosen)), "codex")).toEqual({ model: "a" });
  });

  test("a last value is used only while it is listed, and a list that is not known drops none", () => {
    rememberChoice(undefined, "codex", { mode: "chat", model: "old", effort: "max", permission: "old" });
    const all = { mode: "chat", model: "old", effort: "max", permission: "old" };
    expect(choiceOf(draft(), "codex", ready())).toEqual({ mode: "chat" });
    expect(choiceOf(draft(), "codex")).toEqual(all);
    expect(choiceOf(draft(), "codex", { state: "signIn" })).toEqual(all);
    // Without its models the tool still has a list of permissions.
    const unread = ready({ models: null });
    expect(choiceOf(draft(), "codex", unread)).toEqual({ mode: "chat", model: "old", effort: "max" });
    // The effort goes by the model that is left, which is the tool's own.
    rememberChoice(undefined, "codex", { model: "old", effort: "high" });
    expect(choiceOf(draft(), "codex", ready())).toEqual({ effort: "high" });
  });

  test("a conversation that was chosen last is not kept for a tool that has none any more", () => {
    rememberChoice(undefined, "codex", { mode: "chat" });
    expect(choiceOf(draft(), "codex", { state: "unsupported" })).toEqual({});
    expect(choiceOf(draft(), "codex", { state: "signIn" })).toEqual({ mode: "chat" });
  });

  test("the way of a task that filled the form goes before the last one and after a choice", () => {
    rememberChoice(undefined, "codex", { mode: "chat" });
    const filled = draft({ mode: "cli", modeFilled: true });
    expect(choiceOf(filled, "codex").mode).toBe("cli");
    const chosen = { ...filled, ...choose(filled, "codex", { mode: "chat" }) };
    expect(choiceOf(chosen, "codex").mode).toBe("chat");
    expect(chosen.mode).toBeUndefined();
  });
});

test.each<[string, StartChoice, Parameters<typeof gone>[1], string | undefined]>([
  ["everything is listed", { model: "a", effort: "high", permission: "ask" }, ready(), undefined],
  ["the model", { model: "old", effort: "max", permission: "old" }, ready(), "model"],
  ["the effort of the chosen model", { model: "b", effort: "high" }, ready(), "effort"],
  ["the effort of the tool's own model", { effort: "max" }, ready(), "effort"],
  ["the permission", { permission: "old" }, ready(), "permission"],
  ["a tool without a list of permissions", { permission: "ask" }, ready({ permissions: [] }), "permission"],
  ["a tool that lets no model be chosen", { model: "a" }, ready({ models: [] }), "model"],
  ["an effort where the tool's own model is not told", { effort: "max" }, ready({ models: [MODELS[1]!] }), undefined],
  ["models that were not told", { model: "old", effort: "max" }, ready({ models: null }), undefined],
  ["the permission where no models were told", { permission: "old" }, ready({ models: null }), "permission"],
  ["a tool that is asked, or could not be", { model: "old", permission: "old" }, undefined, undefined],
  ["a tool that is not signed in", { model: "old" }, { state: "signIn" }, undefined],
])("which value is gone: %s", (_, choice, support, key) => {
  expect(gone(choice, support)).toBe(key);
});

describe("what a start leaves behind", () => {
  const project = draft({ kind: "project", projectId: "p" });
  const inPlace = (key: string) => localStorage.getItem(`devbox.startChoices${key}`);

  test("a conversation leaves its values, and with them its way", () => {
    rememberStart(project, "codex", "chat", { permission: "ask" });
    expect(lastChoice("p", "codex")).toEqual({ mode: "chat", permission: "ask" });
    expect(lastChoice(undefined, "codex")).toEqual({});
    // Nobody chose this way: the tool's answer decides again the next time.
    rememberStart(draft({ mode: "chat", modeFilled: true }), "codex", "chat", undefined);
    expect(lastChoice(undefined, "codex")).toEqual({});
    // The conversation that was started last counts as chosen, also in a place that had none yet.
    rememberChoice(undefined, "claude", { mode: "chat" });
    rememberStart(project, "claude", "chat", undefined);
    rememberChoice(undefined, "claude", { mode: "cli", permission: "all" });
    expect(lastChoice("p", "claude")).toEqual({ mode: "chat" });
  });

  test("a conversation that nobody chose leaves no terminal of another place", () => {
    const filled = { ...project, mode: "chat" as const, modeFilled: true };
    rememberChoice(undefined, "codex", { mode: "cli" });
    rememberStart(filled, "codex", "chat", undefined);
    expect(lastChoice("p", "codex")).toEqual({});
    // One that was chosen in this place stays.
    rememberChoice("p", "codex", { mode: "cli" });
    rememberStart(filled, "codex", "chat", undefined);
    expect(lastChoice("p", "codex")).toEqual({ mode: "cli" });
  });

  test("a terminal leaves nothing of another place, which was not seen", () => {
    rememberChoice(undefined, "codex", { mode: "chat", permission: "all" });
    rememberStart(project, "codex", "cli", undefined);
    expect(inPlace(".p")).toBeNull();
    rememberStart({ ...project, ...choose(project, "codex", { mode: "cli" }) }, "codex", "cli", undefined);
    expect(inPlace(".p")).toBe(JSON.stringify({ codex: { mode: "cli" } }));
    // The permission was narrowed since: a conversation in the project goes by that.
    rememberChoice(undefined, "codex", { mode: "chat", permission: "ask" });
    expect(lastChoice("p", "codex")).toEqual({ mode: "cli", permission: "ask" });
  });

  test("a terminal used none of the values, so those of the place's last conversation stay", () => {
    rememberChoice(undefined, "codex", { permission: "all" });
    rememberChoice("p", "codex", { mode: "chat", model: "a", permission: "ask" });
    const chosen = { ...project, ...choose(project, "codex", { mode: "cli", permission: "all" }) };
    rememberStart(chosen, "codex", "cli", undefined);
    expect(lastChoice("p", "codex")).toEqual({ mode: "cli", model: "a", permission: "ask" });
    // Also where it left all of them to the tool.
    rememberChoice("p", "codex", { mode: "chat" });
    rememberStart(chosen, "codex", "cli", undefined);
    expect(lastChoice("p", "codex")).toEqual({ mode: "cli" });
  });

  test("only a conversation takes values, and none at all are not sent", () => {
    expect(settingsOf({ mode: "chat" })).toBeUndefined();
    expect(settingsOf({ mode: "chat", effort: "low" })).toEqual({ effort: "low" });
    expect(settingsOf({ mode: "cli", effort: "low" })).toBeUndefined();
  });
});

test.each(["not json", "[]", "3", JSON.stringify({ codex: { model: 3 } }), JSON.stringify({ codex: "x" })])(
  "a stored value of another shape counts as none: %s",
  (value) => {
    localStorage.setItem("devbox.startChoices", value);
    expect(choiceOf(draft(), "codex")).toEqual({});
    rememberChoice(undefined, "claude", { model: "a" });
    expect(choiceOf(draft(), "claude")).toEqual({ model: "a" });
  },
);

test("only the parts of a choice are read", () => {
  expect(parseChoices({ codex: { mode: "chat", model: null, trust: "yes" }, pi: { mode: "other" } })).toEqual({
    codex: { mode: "chat", model: null },
    pi: {},
  });
});

describe("a stored draft", () => {
  const read = async (stored: object) => {
    localStorage.setItem("devbox.startDraft", JSON.stringify({ state: { draft: stored }, version: 0 }));
    await useStartDraft.persist.rehydrate();
    return useStartDraft.getState().draft;
  };
  afterEach(() => useStartDraft.getState().clear());

  test("of an earlier version is read, and its chosen way belongs to its tool", async () => {
    expect(await read(draft({ prompt: "p" }))).toEqual(draft({ prompt: "p" }));
    const old = await read(draft({ profile: "codex", mode: "chat", modeFilled: false }));
    expect(old).toMatchObject({ profile: "codex", chosen: { codex: { mode: "chat" } } });
    expect(old?.mode).toBeUndefined();
  });

  test("malformed delegation cannot enable a new conversation or discard the prompt", async () => {
    const stored = await read({ ...draft({ prompt: "p" }), delegation: { tool: "codex", pairs: [{ settings: {} }] } });
    expect(stored?.prompt).toBe("p");
    expect(stored?.delegation).toBeUndefined();
  });

  test("keeps a filled way for the first tool", async () => {
    const filled = draft({ mode: "chat", modeFilled: true });
    expect(await read(filled)).toEqual(filled);
  });

  test("is not lost with choices of another shape", async () => {
    const odd = { ...draft({ prompt: "p" }), chosen: { codex: { model: 1 }, claude: { model: "a" } } };
    expect(await read(odd)).toMatchObject({ prompt: "p", chosen: { claude: { model: "a" } } });
    expect(await read({ ...draft({ prompt: "p" }), chosen: "x" })).toMatchObject({ prompt: "p" });
  });
});

test("a resumed tool gets the current default instead of the model and effort the user cleared", () => {
  const past = draft({
    past: { task: "old", alone: false },
    mode: "chat",
    chosen: { pi: { model: null, effort: null } },
  });
  const support = ready({ models: [{ ...MODELS[0], defaultEffort: "low" }, MODELS[1]] });
  expect(settingsOf(choiceOf(past, "pi", support))).toEqual({ model: "a", effort: "low" });
  const next = { ...past, ...choose(past, "pi", { model: "b" }) };
  expect(settingsOf(choiceOf(next, "pi", support))).toEqual({ model: "b" });
});
