import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { AgentPreset, ChatSupport } from "../../../rpc/gen/rpc";
import { chatReady } from "../test-fixtures";
import { type AgentDraft, useAgentsUi } from "../ui";
import { emptyForm, openStart, radio, startButton } from "./start-chat";
import type { StartWire } from "./start-wire";
import { useStartDraft } from "./startDraft";

const lists = chatReady({
  models: [{ value: "b", label: "모델 B", efforts: ["low"], isDefault: true }],
  permissions: [
    { value: "ask", label: "묻고 실행", note: "" },
    { value: "all", label: "모두 허용", note: "" },
  ],
});
const preset = (name: string, over: Partial<AgentPreset> = {}): AgentPreset => ({
  id: `s-${name}`,
  version: 1,
  name,
  profile: "codex",
  mode: "chat",
  settings: {},
  ...over,
});

beforeEach(emptyForm);
afterEach(() => act(() => useAgentsUi.getState().setCreating(false)));

/** The dialog, with the stored profiles as `stored` has them at the time. */
async function openMenu(stored: AgentPreset[], filled: AgentDraft = { prompt: "p" }, support: ChatSupport = lists) {
  const opened = await openStart(support, filled);
  opened.wire.answers["agents.presets"] = () => ({ result: { items: stored } });
  await waitFor(() => expect(startButton()).toBeEnabled());
  const open = async () => {
    await userEvent.click(screen.getByRole("button", { name: "시작 프로필" }));
    return screen.findByRole("menu");
  };
  return { ...opened, open };
}
const item = (name: RegExp | string) => screen.findByRole("menuitem", { name });
const summary = () => screen.getByText("자세히").closest("summary")!;
const field = (name: string) => screen.getByRole("textbox", { name });
const saves = (wire: StartWire) => wire.requests("agents.preset_save").map((message) => message.params);
const answer = (wire: StartWire, result: AgentPreset) => act(async () => wire.reply("agents.preset_save", result));
const refuse = (wire: StartWire, code: string) =>
  act(async () =>
    wire.deliver({ type: "response", id: wire.request("agents.preset_save", -1).id, error: { code, detail: {} } }),
  );
async function openSave(open: () => Promise<HTMLElement>) {
  await open();
  await userEvent.click(await item("지금 값을 저장…"));
  return screen.findByRole("dialog", { name: "시작 프로필 저장" });
}

test("a start profile brings its tool, way and values, and leaves the rest of the form", async () => {
  const all = [
    preset("넓게", { settings: { model: "b", permission: "all" } }),
    preset("터미널로", { mode: "cli" }),
    preset("없는 도구", { profile: "gone" }),
  ];
  const { wire, open } = await openMenu(all, { prompt: "p", title: "제목", kind: "managed", projectId: null });
  await open();
  // The permission is read before anything is picked.
  expect(await item(/^넓게/)).toHaveTextContent(
    /Codex · 대화 · 모델 .+ · 추론 수준 도구 설정대로 · 권한 (all|모두 허용)/,
  );
  expect(await item(/^터미널로/)).toHaveTextContent("Codex · 터미널");
  const missing = await item(/^없는 도구/);
  expect(missing).toHaveTextContent("도구를 찾을 수 없음");
  expect(missing).toHaveAttribute("aria-disabled", "true");
  await userEvent.click(await item(/^넓게/));
  await waitFor(() => expect(summary()).toHaveTextContent("모델 모델 B · 추론 수준 도구 설정대로 · 권한 모두 허용"));
  expect(screen.getByLabelText("지시문")).toHaveValue("p");
  await waitFor(() => expect(startButton()).toBeEnabled());
  await userEvent.click(startButton());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  expect(wire.starts()[0]).toMatchObject({
    profile: "codex",
    mode: "chat",
    settings: { model: "b", permission: "all" },
    title: "제목",
    target: { kind: "managed" },
  });
});

test("a cell the profile leaves to the tool takes the place of a last value", async () => {
  localStorage.setItem("devbox.startChoices", JSON.stringify({ codex: { permission: "all" } }));
  const { open } = await openMenu([preset("좁게", { settings: { model: "b" } })], { prompt: "p", profile: "codex" });
  expect(summary()).toHaveTextContent("권한 모두 허용");
  await open();
  await userEvent.click(await item(/^좁게/));
  await waitFor(() =>
    expect(summary()).toHaveTextContent("모델 모델 B · 추론 수준 도구 설정대로 · 권한 도구 설정대로"),
  );
});

test("a value of a profile that is gone stops the start", async () => {
  const { open } = await openMenu([preset("옛것", { settings: { permission: "old" } })]);
  await open();
  await userEvent.click(await item(/^옛것/));
  expect(await screen.findByText("old는 지금 고를 수 없습니다. 다시 고르세요.")).toBeInTheDocument();
  expect(startButton()).toBeDisabled();
});

test("a list that cannot be read says so and can be asked for again without closing", async () => {
  const { wire, open } = await openMenu([]);
  wire.answers["agents.presets"] = () => ({ error: { code: "internal" } });
  const menu = await open();
  const again = await item("다시 시도");
  expect(menu).toHaveTextContent("시작 프로필을 불러오지 못했습니다");
  wire.answers["agents.presets"] = () => ({ result: { items: [preset("하나")] } });
  await userEvent.click(again);
  expect(await item(/^하나/)).toBeInTheDocument();
  expect(screen.queryByRole("menuitem", { name: "다시 시도" })).toBeNull();
});

test("a press while the request is on its way opens nothing later", async () => {
  const { wire } = await openMenu([]);
  await userEvent.click(startButton());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  const button = screen.getByRole("button", { name: "시작 프로필" });
  expect(button).toHaveAttribute("aria-disabled", "true");
  await userEvent.click(button);
  await act(async () => wire.fail("agents.start"));
  await waitFor(() => expect(startButton()).toBeEnabled());
  expect(button).not.toHaveAttribute("aria-disabled");
  expect(screen.queryByRole("menu")).toBeNull();
});

test("what is saved is what the dialog shows", async () => {
  const { wire, open } = await openMenu([], { prompt: "p", profile: "codex" });
  fireEvent.click(summary());
  await userEvent.click(screen.getByRole("button", { name: /^권한 / }));
  await userEvent.click(await screen.findByRole("menuitemradio", { name: "모두 허용" }));
  const dialog = await openSave(open);
  expect(dialog).toHaveTextContent("Codex · 대화 · 모델 도구 설정대로 · 추론 수준 도구 설정대로 · 권한 모두 허용");
  const save = within(dialog).getByRole("button", { name: "저장" });
  expect(save).toHaveAttribute("aria-disabled", "true");
  await userEvent.click(save);
  expect(saves(wire)).toEqual([]);
  // Nothing typed here reaches the form behind.
  await userEvent.type(field("이름"), "  넓게 {Control>}{Enter}{/Control}");
  expect(wire.starts()).toEqual([]);
  await userEvent.click(save);
  await waitFor(() => expect(saves(wire)).toHaveLength(1));
  expect(saves(wire)[0]).toEqual({ name: "넓게", profile: "codex", mode: "chat", settings: { permission: "all" } });
  await answer(wire, preset("넓게"));
  await waitFor(() => expect(screen.queryByRole("dialog", { name: "시작 프로필 저장" })).toBeNull());
  expect(useStartDraft.getState().draft).toMatchObject({ prompt: "p" });
});

test("a terminal is saved without values", async () => {
  const { wire, open } = await openMenu([], { prompt: "p" });
  await userEvent.click(radio("터미널"));
  const dialog = await openSave(open);
  expect(dialog).toHaveTextContent("Claude Code · 터미널");
  await userEvent.type(field("이름"), "터미널{Enter}");
  await waitFor(() => expect(saves(wire)).toHaveLength(1));
  expect(saves(wire)[0]).toEqual({ name: "터미널", profile: "claude", mode: "cli", settings: {} });
});

test("the same name asks, and saves with the version of the row", async () => {
  const stored = [preset("Fast", { version: 4, settings: { permission: "ask" } })];
  const { wire, open } = await openMenu(stored);
  await openSave(open);
  await userEvent.type(field("이름"), "fast{Enter}");
  const title = "같은 이름의 시작 프로필을 이 값으로 바꿀까요?";
  const question = await screen.findByRole("dialog", { name: title });
  expect(question).toHaveTextContent(/Codex · 대화 · .*권한 (ask|묻고 실행)/);
  expect(saves(wire)).toEqual([]);
  await userEvent.click(within(question).getByRole("button", { name: "취소" }));
  expect(field("이름")).toHaveValue("fast");
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await userEvent.click(
    within(await screen.findByRole("dialog", { name: title })).getByRole("button", { name: "바꾸기" }),
  );
  await waitFor(() => expect(saves(wire)).toHaveLength(1));
  expect(saves(wire)[0]).toMatchObject({ id: "s-Fast", version: 4, name: "fast", profile: "claude" });
  // Another window was faster: the list is read again, and the name is still there.
  stored[0] = preset("Fast", { version: 5 });
  await refuse(wire, "agents.preset_changed");
  expect(await screen.findByText(/다른 창에서 이 시작 프로필을 바꿨습니다/)).toBeInTheDocument();
  expect(field("이름")).toHaveValue("fast");
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await userEvent.click(
    within(await screen.findByRole("dialog", { name: title })).getByRole("button", { name: "바꾸기" }),
  );
  await waitFor(() => expect(saves(wire)).toHaveLength(2));
  expect(saves(wire)[1]).toMatchObject({ id: "s-Fast", version: 5 });
});

test("a name that another window took meanwhile asks as well", async () => {
  const stored: AgentPreset[] = [];
  const { wire, open } = await openMenu(stored);
  await openSave(open);
  await userEvent.type(field("이름"), "새것{Enter}");
  await waitFor(() => expect(saves(wire)).toHaveLength(1));
  stored.push(preset("새것", { version: 2 }));
  await refuse(wire, "agents.preset_name_taken");
  expect(
    await screen.findByRole("dialog", { name: "같은 이름의 시작 프로필을 이 값으로 바꿀까요?" }),
  ).toBeInTheDocument();
});

test("a name is not saved while a syllable is composed, and a refusal keeps what was typed", async () => {
  const { wire, open } = await openMenu([]);
  await openSave(open);
  const name = field("이름");
  fireEvent.compositionStart(name);
  fireEvent.change(name, { target: { value: "한" } });
  fireEvent.submit(name.closest("form")!);
  expect(saves(wire)).toEqual([]);
  fireEvent.compositionEnd(name);
  fireEvent.submit(name.closest("form")!);
  await waitFor(() => expect(saves(wire)).toHaveLength(1));
  await refuse(wire, "agents.preset_limit");
  expect(await screen.findByText(/시작 프로필은 50개까지 저장할 수 있습니다/)).toBeInTheDocument();
  expect(name).toHaveValue("한");
});

test("a name that cannot be saved says why", async () => {
  const { wire, open } = await openMenu([]);
  const dialog = await openSave(open);
  const save = within(dialog).getByRole("button", { name: "저장" });
  expect(save).toHaveAccessibleDescription("이름을 적으면 저장할 수 있습니다.");
  fireEvent.change(field("이름"), { target: { value: "가".repeat(61) } });
  expect(save).toHaveAccessibleDescription("이름을 60자 이내로 줄여 주세요.");
  await userEvent.type(field("이름"), "{Enter}");
  expect(saves(wire)).toEqual([]);
});
