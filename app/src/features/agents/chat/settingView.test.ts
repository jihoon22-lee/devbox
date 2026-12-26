import type { ChatConversation, ChatPending, PendingState } from "../../../rpc/gen/rpc";
import { conversation } from "../test-fixtures";
import { effortText, type SettingKey, settingText, settingView, widening } from "./settingView";
import { type ToolText, toolText } from "./toolText";

const COMMON = toolText("none");
const AS_CONFIGURED = "묻지 않고 실행합니다.";
const RUNS_FREELY: ToolText = { ...COMMON, asConfigured: () => AS_CONFIGURED };

const MODELS: ChatConversation["models"] = [
  { value: "a", label: "A", efforts: ["low", "high"], isDefault: true },
  { value: "b", label: "B", efforts: ["low"], isDefault: false },
  { value: "bare", label: "맨 모델", efforts: [], isDefault: false },
];
const PERMISSIONS = [
  { value: "ask", label: "실행 전에 묻기", note: "명령마다 먼저 묻습니다" },
  { value: "all", label: "모두 허용", note: "묻지 않고 씁니다" },
];
const SET = "도구 설정대로";
const UNKNOWN = "확인 전";

type State = Partial<ChatConversation>;
const by = (how: "withInstruction" | "byItself" | "reopen"): State["applies"] => ({
  model: how,
  effort: how,
  permission: [how, how],
  permissionDefault: how,
});
const chat = (state: State = {}) => conversation("c", { models: MODELS, permissions: PERMISSIONS, ...state });
const view = (key: SettingKey, state: State = {}, text = COMMON) => settingView(chat(state), key, text);
const said = (key: SettingKey, state: State = {}) => settingText(view(key, state));
const row = (
  key: SettingKey,
  value: string | null,
  state: PendingState,
  message: string | null = null,
): ChatPending => ({
  key,
  value,
  state,
  message,
  atMs: 1,
});
const turn = { id: "t", by: "user" as const, startedMs: 1 };

describe("what is shown", () => {
  test.each<[PendingState, string, string | undefined]>([
    ["waiting", "지금 A · 다음 지시부터 B", "next"],
    ["asked", "지금 A · B로 바꾸는 중…", "changing"],
    ["confirm", "지금 A · B로 바꾸려면 확인이 필요합니다", "confirm"],
    ["refused", "A", undefined],
  ])("a change that is %s", (state, text, how) => {
    const chosen = state === "refused" ? {} : { model: "b" };
    const shown = view("model", { reported: { model: "a" }, chosen, pending: [row("model", "b", state)] });
    expect(settingText(shown)).toBe(text);
    expect(shown.next?.how).toBe(how);
    expect(shown.below).toBeUndefined();
  });

  test("the particle goes by how the name ends, and the tool's own setting has none", () => {
    const pending = (value: string | null) => ({
      reported: { permission: { value: "ask", detail: "" } },
      chosen: value === null ? {} : { permission: value },
      pending: [row("permission", value, "asked")],
    });
    expect(said("permission", pending("all"))).toBe("지금 실행 전에 묻기 · 모두 허용으로 바꾸는 중…");
    expect(said("permission", pending(null))).toBe("지금 실행 전에 묻기 · 도구 설정대로 바꾸는 중…");
    const effort = (value: string) =>
      said("effort", { chosen: { effort: value }, carried: {}, pending: [row("effort", value, "asked")] });
    expect(effort("medium")).toBe("지금 도구 설정대로 · 보통으로 바꾸는 중…");
    expect(effort("minimal")).toBe("지금 도구 설정대로 · 최소로 바꾸는 중…");
  });

  test.each([
    ["high", "높음으로"],
    ["low", "낮음으로"],
    ["off", "끔으로"],
    ["", "없음으로"],
  ])("the particle after the name of the effort %j: %s", (value, toward) => {
    const state = { reported: { effort: "minimal" }, chosen: { effort: value } };
    expect(said("effort", { ...state, pending: [row("effort", value, "asked")] })).toBe(
      `지금 최소 · ${toward} 바꾸는 중…`,
    );
  });

  test("a value that goes with an instruction waits for the next one that is taken", () => {
    const old = { chosen: { model: "b" }, reported: { model: "a" }, carried: { model: "a" } };
    expect(said("model", { ...old, turn })).toBe("지금 A · 다음 지시부터 B");
    // A turn without an instruction, such as a compaction, takes nothing along.
    expect(said("model", old)).toBe("지금 A · 다음 지시부터 B");
    expect(said("model", { ...old, reported: { model: "b" }, carried: { model: "b" } })).toBe("B");
    const back = { chosen: {}, reported: { model: "a" }, turn };
    expect(said("model", { ...back, carried: { model: "a" } })).toBe("지금 A · 다음 지시부터 도구 설정대로");
    expect(said("model", { ...back, carried: null })).toBe("A");
  });

  test("a value the tool takes by itself waits only while the tool is off or opens", () => {
    const state = {
      applies: by("byItself"),
      chosen: { effort: "high" },
      reported: { effort: "low" },
      carried: { effort: "low" },
    };
    expect(said("effort", { ...state, process: "off" })).toBe("지금 낮음 · 다음 지시부터 높음");
    expect(said("effort", { ...state, process: "starting" })).toBe("지금 낮음 · 다음 지시부터 높음");
    expect(view("effort", state).next).toBeUndefined();
  });

  test("a tool that uses another value than the chosen one is told below", () => {
    const state = { chosen: { model: "b" }, reported: { model: "a" }, carried: { model: "b" } };
    expect(said("model", state)).toBe("A");
    expect(view("model", state).below).toBe("고른 값은 B인데 도구가 A를 쓰고 있습니다.");
    const permission = { chosen: { permission: "ask" }, carried: { permission: "ask" } };
    const other = { ...permission, reported: { permission: { value: "all", detail: "never" } } };
    expect(view("permission", other).below).toBe("고른 값은 실행 전에 묻기인데 도구가 모두 허용을 쓰고 있습니다.");
    // Not told is not another value.
    expect(view("permission", { ...permission, reported: { permission: { detail: "" } } }).below).toBeUndefined();
  });

  test("what the tool said stays the present value while the chosen one changes again", () => {
    const state = { reported: { effort: "low" }, chosen: { effort: "max" }, pending: [row("effort", "high", "asked")] };
    expect(view("effort", state).now).toBe("낮음");
    expect(said("effort", state)).toBe("지금 낮음 · 최대로 바꾸는 중…");
  });

  test("names come from the lists, and a value that is not listed is shown as it came", () => {
    expect(said("model", { reported: { model: "a" } })).toBe("A");
    expect(said("model", { reported: { model: "later" } })).toBe("later");
    expect(said("model", { models: null, reported: { model: "a" } })).toBe("a");
    // A model without effort option is told with an empty one.
    expect(said("effort", { reported: { effort: "" } })).toBe("없음");
    expect(said("permission", { reported: { permission: { value: "ask", detail: "" } } })).toBe("실행 전에 묻기");
  });

  test("a permission that is not in the list is named only if one was chosen", () => {
    const reported = { permission: { detail: "on-request · workspaceWrite" } };
    expect(said("permission", { reported })).toBe(SET);
    const chosen = { permission: "ask" };
    expect(said("permission", { reported, chosen, carried: chosen })).toBe("on-request · workspaceWrite");
  });

  test("nothing told and nothing chosen is the tool's own setting", () => {
    for (const key of ["model", "effort", "permission"] as const) expect(said(key)).toBe(SET);
  });

  test.each<[string, ChatConversation["reported"]]>([
    ["no permission", {}],
    ["an empty one", { permission: { detail: "" } }],
  ])("a permission the tool does not tell of: %s", (_name, reported) => {
    const chosen = { permission: "all" };
    const next = "다음 지시부터 모두 허용";
    expect(said("permission", { reported, chosen, turn, carried: {} })).toBe(`지금 ${SET} · ${next}`);
    expect(said("permission", { reported, chosen, process: "starting" })).toBe(`${UNKNOWN} · ${next}`);
    for (const how of ["withInstruction", "reopen"] as const) {
      const open = view("permission", { reported, chosen, carried: chosen, applies: by(how) }, RUNS_FREELY);
      expect(settingText(open)).toBe(UNKNOWN);
      expect(open.below).toBeUndefined();
    }
    expect(said("permission", { reported, carried: {}, applies: by("reopen") })).toBe(SET);
  });

  test("a value in use that nobody told of is not guessed", () => {
    expect(said("model", { chosen: { model: "b" }, carried: { model: "b" } })).toBe(UNKNOWN);
  });

  test("a tool that asks nothing by its own setting says so as long as nothing is chosen", () => {
    const below = (state: State) => view("permission", state, RUNS_FREELY).below;
    expect(below({ reported: { permission: { detail: "Build" } } })).toBe(AS_CONFIGURED);
    expect(below({ reported: { permission: { detail: "" } } })).toBe(AS_CONFIGURED);
    const chosen = { permission: "ask" };
    const waits = { chosen, applies: by("reopen"), pending: [row("permission", "ask", "waiting")], carried: {} };
    expect(below(waits)).toBe(AS_CONFIGURED);
    expect(below({ chosen, carried: chosen, applies: by("reopen") })).toBeUndefined();
    expect(view("model", {}, RUNS_FREELY).below).toBeUndefined();
  });
});

describe("what can be chosen", () => {
  const labels = (key: SettingKey, state: State = {}) => view(key, state).choices.map((choice) => choice.label);

  test("models in their order, the default one marked", () => {
    const { choices, chosen, message } = view("model", { chosen: { model: "b" } });
    expect(choices).toEqual([
      { value: null, label: SET },
      { value: "a", label: "A", mark: "기본" },
      { value: "b", label: "B" },
      { value: "bare", label: "맨 모델" },
    ]);
    expect([chosen, message]).toEqual(["b", undefined]);
  });

  test("a model that does not take the chosen effort says what becomes of it", () => {
    const marks = view("model", { chosen: { effort: "high" } }).choices.map((choice) => choice.mark);
    expect(marks).toEqual([undefined, "기본", "추론은 도구 설정대로", "추론은 도구 설정대로"]);
    expect(view("model", { chosen: { effort: "max" } }).choices[1]!.mark).toBe("기본 · 추론은 도구 설정대로");
  });

  test("the efforts of the model that is chosen, or else in use, or else the default one", () => {
    expect(view("effort").choices).toEqual([
      { value: null, label: SET },
      { value: "low", label: "낮음", mark: "low" },
      { value: "high", label: "높음", mark: "high" },
    ]);
    expect(labels("effort", { reported: { model: "b" } })).toEqual([SET, "낮음"]);
    expect(labels("effort", { reported: { model: "a" }, chosen: { model: "b" } })).toEqual([SET, "낮음"]);
  });

  test("permissions with their notes, narrowest first, and which open the tool again", () => {
    const applies = { ...by("withInstruction")!, permission: ["byItself" as const, "reopen" as const] };
    expect(view("permission", { applies }).choices).toEqual([
      { value: null, label: SET, note: "도구 설정에 적힌 권한을 씁니다." },
      { value: "ask", label: "실행 전에 묻기", note: "명령마다 먼저 묻습니다" },
      { value: "all", label: "모두 허용", note: "묻지 않고 씁니다", mark: "다시 열어 적용" },
    ]);
    const first = settingView(chat({ applies: by("reopen") }), "permission", RUNS_FREELY).choices[0];
    expect(first).toEqual({ value: null, label: SET, note: AS_CONFIGURED, mark: "다시 열어 적용" });
  });

  test("what was chosen here is not told as a setting of omp", () => {
    const yolo = { reported: { permission: { value: "yolo", detail: "yolo" } }, applies: by("reopen") };
    const omp = (over: State) => view("permission", { ...yolo, ...over }, toolText("omp"));
    const configured = omp({ carried: {} });
    expect(configured.choices[0]!.note).toBe("omp 설정대로 묻지 않고 실행합니다.");
    expect(configured.below).toBe("omp 설정대로 묻지 않고 실행합니다.");
    const chosen = { permission: "yolo" };
    const here = omp({ chosen, carried: chosen });
    expect(here.choices[0]!.note).toBe("도구 설정에 적힌 권한을 씁니다.");
    expect(here.below).toBeUndefined();
  });

  const only = { permissions: [PERMISSIONS[1]!], applies: { ...by("reopen")!, permission: ["reopen" as const] } };
  const told = { reported: { permission: { value: "all", detail: "yolo" } } };
  test.each<[string, SettingKey, State, string]>([
    ["no list of models yet", "model", { models: null }, "도구가 모델 목록을 알려 주면 고를 수 있습니다."],
    ["a tool without models", "model", { models: [] }, "이 도구에서는 모델을 바꿀 수 없습니다."],
    ["efforts without a list", "effort", { models: null }, "이 모델이 받는 추론 수준을 아직 모릅니다."],
    [
      "efforts of a model that is not listed",
      "effort",
      { reported: { model: "later" } },
      "이 모델이 받는 추론 수준을 아직 모릅니다.",
    ],
    ["a model without efforts", "effort", { reported: { model: "bare" } }, "이 모델에는 추론 수준이 없습니다."],
    [
      "no permission to choose",
      "permission",
      { permissions: [] },
      "이 대화에서는 권한을 바꿀 수 없습니다. 도구 설정대로 실행합니다.",
    ],
    ["one permission that is in use", "permission", { ...only, ...told }, "묻지 않고 씁니다"],
  ])("nothing: %s", (_name, key, state, message) => {
    const shown = view(key, state);
    expect(shown.choices).toEqual([]);
    expect(shown.message).toBe(message);
  });

  test("a chosen value can be taken back also where nothing else can be chosen", () => {
    expect(labels("permission", { permissions: [], chosen: { permission: "ask" } })).toEqual([SET]);
    expect(labels("model", { models: null, chosen: { model: "x" } })).toEqual([SET]);
    expect(labels("effort", { models: null, chosen: { effort: "high" } })).toEqual([SET]);
  });

  test("one permission can be chosen if the tool did not tell that it uses it, or if one is chosen", () => {
    for (const state of [only, { ...only, ...told, chosen: { permission: "all" } }]) {
      const shown = view("permission", state);
      expect(shown.choices.map((choice) => choice.label)).toEqual([SET, "모두 허용"]);
      expect(shown.message).toBeUndefined();
    }
  });
});

describe("what a wider permission is asked with", () => {
  const ask = (state: State, value: string | null, text = COMMON) => widening(chat(state), value, text);
  const uses = (value: string): State => ({ reported: { permission: { value, detail: "" } } });

  test("it names both, and the tool's own setting may be wider", () => {
    expect(ask(uses("ask"), "all")).toEqual({
      now: "실행 전에 묻기",
      next: "모두 허용",
      note: "묻지 않고 씁니다",
      known: true,
      requests: false,
    });
    expect(ask({ ...uses("ask"), requests: [4] }, null)).toEqual({
      now: "실행 전에 묻기",
      next: SET,
      note: "도구 설정에 적힌 권한을 씁니다. 지금보다 넓을 수 있습니다.",
      known: true,
      requests: true,
    });
    expect(ask(uses("ask"), null, RUNS_FREELY).note).toBe(`${AS_CONFIGURED} 지금보다 넓을 수 있습니다.`);
  });

  // As the daemon does: what an ended tool used allows nothing, and before a tool has told, what was chosen counts.
  test.each<[string, State, boolean]>([
    ["not told", { reported: { permission: { detail: "Build" } } }, false],
    ["told as one that is not listed", uses("later"), false],
    ["nothing told nor chosen", {}, false],
    ["not told yet, but chosen", { chosen: { permission: "ask" } }, true],
    ["told by a tool that has ended", { ...uses("ask"), process: "off" }, false],
    ["chosen for a tool that is off", { ...uses("later"), process: "off", chosen: { permission: "ask" } }, true],
  ])("whether it can be compared: %s", (_name, state, known) => {
    expect(ask(state, "all").known).toBe(known);
    expect(ask(state, null).known).toBe(true);
  });

  // The daemon compares with the chosen one then, so what the tool used is not said to be compared.
  test.each<[string, State, string, string, boolean]>([
    ["nothing chosen", uses("ask"), "all", SET, false],
    ["nothing chosen and narrower than what it used", uses("all"), "ask", SET, false],
    [
      "another one chosen",
      { ...uses("all"), chosen: { permission: "ask" } },
      "all",
      "모두 허용 · 다음 지시부터 실행 전에 묻기",
      true,
    ],
    [
      "another one chosen that went along before",
      { ...uses("all"), chosen: { permission: "ask" }, carried: { permission: "ask" } },
      "all",
      "모두 허용 · 다음 지시부터 실행 전에 묻기",
      true,
    ],
    ["the same one chosen", { ...uses("ask"), chosen: { permission: "ask" } }, "all", "실행 전에 묻기", true],
    ["nothing told", { chosen: { permission: "ask" } }, "all", "확인 전 · 다음 지시부터 실행 전에 묻기", true],
  ])("with the tool off: %s", (_name, state, value, now, known) => {
    for (const process of ["off", "starting"] as const)
      expect(ask({ ...state, process }, value)).toMatchObject({ now, known });
  });
});

test.each([
  ["off", "끔"],
  ["none", "끔"],
  ["minimal", "최소"],
  ["low", "낮음"],
  ["medium", "보통"],
  ["high", "높음"],
  ["xhigh", "아주 높음"],
  ["max", "최대"],
  ["default", "기본"],
  ["", "없음"],
  ["ultra", "ultra"],
  ["constructor", "constructor"],
])("the effort %j is called %s", (value, text) => {
  expect(effortText(value)).toBe(text);
});

test("a tool the user registered decides its permissions itself, and its record is not looked into", () => {
  const goose = toolText("registered:goose");
  expect(view("permission", { permissions: [] }, goose).message).toBe(
    "이 도구의 권한은 도구 자신의 설정을 따릅니다. Devbox는 도구가 묻는 것만 보입니다.",
  );
  expect(goose.history).toBe(false);
  // The id of a profile may be that of a known tool.
  expect(toolText("registered:claude")).toEqual(goose);
});
