import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { AgentPreset } from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
import { StartWire } from "../agents/start/start-wire";
import { profiles } from "../agents/test-fixtures";
import { StartPresets } from "./StartPresets";

const preset = (name: string, over: Partial<AgentPreset> = {}): AgentPreset => ({
  id: `s-${name}`,
  version: 1,
  name,
  profile: "codex",
  mode: "chat",
  settings: {},
  ...over,
});
async function setup(...stored: AgentPreset[]) {
  const wire = new StartWire({});
  wire.answers["agents.profiles"] = () => ({ result: { items: profiles } });
  wire.answers["agents.presets"] = () => ({ result: { items: [...stored] } });
  render(
    <RpcProvider client={wire.client}>
      <StartPresets />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.presets").length).toBeGreaterThan(0));
  const refuse = (method: string, code: string) =>
    act(async () => wire.deliver({ type: "response", id: wire.request(method, -1).id, error: { code, detail: {} } }));
  return { wire, stored, refuse };
}
const row = async (name: string) => (await screen.findByText(name)).closest("li")!;
const press = async (name: string, button: string) =>
  userEvent.click(within(await row(name)).getByRole("button", { name: `${name} ${button}` }));

test("each start profile has its name, tool and values", async () => {
  const { wire } = await setup(
    preset("넓게", { settings: { model: "b", permission: "all" } }),
    preset("없는 도구", { profile: "gone", mode: "cli" }),
  );
  expect(await row("넓게")).toHaveTextContent("Codex · 대화 · 모델 b · 추론 수준 도구 설정대로 · 권한 all");
  await waitFor(async () => expect(await row("없는 도구")).toHaveTextContent("gone(도구를 찾을 수 없음) · 터미널"));
  // The settings ask no tool.
  expect(wire.requests("agents.capabilities")).toEqual([]);
});

test("without one, the place to save one is said", async () => {
  await setup();
  expect(await screen.findByText(/저장한 시작 프로필이 없습니다/)).toBeInTheDocument();
});

test("a new name goes with the values and the version of the row", async () => {
  const { wire, stored } = await setup(preset("하나", { version: 3, settings: { effort: "low" } }));
  await press("하나", "이름 바꾸기");
  const name = await screen.findByRole("textbox", { name: "이름" });
  expect(name).toHaveValue("하나");
  await userEvent.clear(name);
  await userEvent.type(name, "둘{Enter}");
  await waitFor(() => expect(wire.requests("agents.preset_save")).toHaveLength(1));
  const next = { id: "s-하나", name: "둘", profile: "codex", mode: "chat", settings: { effort: "low" } } as const;
  expect(wire.request("agents.preset_save").params).toEqual({ ...next, version: 3 });
  stored[0] = { ...next, version: 4 };
  await act(async () => wire.reply("agents.preset_save", stored[0]));
  expect(await row("둘")).toBeInTheDocument();
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("what another window changed is read again, and its values are seen", async () => {
  const { wire, stored, refuse } = await setup(preset("하나", { settings: { permission: "ask" } }));
  await press("하나", "이름 바꾸기");
  const name = await screen.findByRole("textbox", { name: "이름" });
  await userEvent.type(name, "!{Enter}");
  await waitFor(() => expect(wire.requests("agents.preset_save")).toHaveLength(1));
  stored[0] = preset("하나", { version: 2, settings: { permission: "all" } });
  await refuse("agents.preset_save", "agents.preset_changed");
  expect(await screen.findByText(/다른 창에서 이 시작 프로필을 바꿨습니다/)).toBeInTheDocument();
  await waitFor(() => expect(screen.getByText(/권한 all/)).toBeInTheDocument());
  // What was typed is still there, and the next press goes with what is seen now.
  expect(name).toHaveValue("하나!");
  await userEvent.type(name, "{Enter}");
  await waitFor(() => expect(wire.requests("agents.preset_save")).toHaveLength(2));
  expect(wire.request("agents.preset_save", -1).params).toMatchObject({
    version: 2,
    name: "하나!",
    settings: { permission: "all" },
  });
});

test("a profile is removed at once, and one that was changed meanwhile is not", async () => {
  const { wire, stored, refuse } = await setup(preset("하나"), preset("둘", { version: 7 }));
  await press("하나", "지우기");
  await waitFor(() => expect(wire.requests("agents.preset_delete")).toHaveLength(1));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(wire.request("agents.preset_delete").params).toEqual({ id: "s-하나", version: 1 });
  stored.shift();
  await act(async () => wire.reply("agents.preset_delete", { rev: "2" }));
  await waitFor(() => expect(screen.queryByText("하나")).toBeNull());
  // The focus does not fall out of the list.
  await waitFor(() => expect(screen.getByRole("button", { name: "둘 지우기" })).toHaveFocus());

  await press("둘", "지우기");
  await waitFor(() => expect(wire.requests("agents.preset_delete")).toHaveLength(2));
  stored[0] = preset("둘", { version: 8, settings: { permission: "all" } });
  await refuse("agents.preset_delete", "agents.preset_changed");
  expect(await screen.findByText(/다른 창에서 이 시작 프로필을 바꿨습니다/)).toBeInTheDocument();
  await waitFor(async () => expect(await row("둘")).toHaveTextContent("권한 all"));
});

test("rows stay when they cannot be read again", async () => {
  const { wire } = await setup(preset("하나"));
  await row("하나");
  wire.answers["agents.presets"] = () => ({ error: { code: "internal" } });
  await press("하나", "지우기");
  await waitFor(() => expect(wire.requests("agents.preset_delete")).toHaveLength(1));
  await act(async () => wire.reply("agents.preset_delete", { rev: "2" }));
  const again = await screen.findByRole("button", { name: "다시 시도" });
  expect(await row("하나")).toBeInTheDocument();
  wire.answers["agents.presets"] = () => ({ result: { items: [] } });
  await userEvent.click(again);
  expect(await screen.findByText(/저장한 시작 프로필이 없습니다/)).toBeInTheDocument();
});
