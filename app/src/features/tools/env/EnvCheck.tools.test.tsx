import { act, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, vi } from "vitest";
import { useAgentsUi } from "../../agents/ui";
import { useCurrentProject } from "../../projects/store";
import { registerSettingsNavigation, useSettingsUi } from "../../settings/open";
import { useFavouriteTools } from "./favourites";
import { card, found, inCard, plainRow, showEnv, toolRow } from "./test-env";

const native = vi.hoisted(() => ({ invoke: vi.fn(), popout: vi.fn(), terminal: vi.fn(), choose: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke }));
vi.mock("../../terminal/popout", () => ({ openPopout: native.popout }));
vi.mock("../../terminal/newTerminal", () => ({
  openNewTerminal: native.terminal,
  chooseNewTerminalFolder: native.choose,
}));

beforeEach(() => {
  native.invoke.mockReset().mockResolvedValue(undefined);
  native.popout.mockReset().mockResolvedValue(undefined);
  native.terminal.mockReset().mockResolvedValue(true);
  native.choose.mockReset();
  useFavouriteTools.setState({ ids: [] });
  useCurrentProject.getState().set(undefined);
  useAgentsUi.getState().setCreating(false);
});
afterEach(() => vi.useRealTimers());

const claude = () => [
  toolRow("claude", {
    login: found("/usr/bin/claude"),
    interactive: found("/fixture/.local/bin/claude"),
    runs: "interactive",
    version: "2.1.300",
    signIn: "file",
  }),
  plainRow("auth.claude"),
  plainRow("hook.claude"),
];
/** These three carry the tool's name in their accessible name. */
const NAMED = ["다시 점검", "즐겨찾기", "설치 안내"];
const press = (name: string, button: string) =>
  inCard(name).getByRole("button", { name: NAMED.includes(button) ? `${name} ${button}` : button });

it("shows both shells' executables and marks the one in use", async () => {
  const { user } = await showEnv([...claude(), toolRow("git", { interactive: found("/opt/git") })]);
  await user.click(press("Claude Code", "Claude Code"));
  await user.click(press("Git", "Git"));
  const line = (name: string, shell: string) => inCard(name).getByText(shell).closest("p")!;
  expect(line("Claude Code", "로그인 셸")).toHaveTextContent("/usr/bin/claude");
  expect(line("Claude Code", "로그인 셸")).not.toHaveTextContent("사용 중");
  expect(line("Claude Code", "대화형 셸")).toHaveTextContent("/fixture/.local/bin/claude");
  expect(line("Claude Code", "대화형 셸")).toHaveTextContent("사용 중");
  expect(line("Git", "로그인 셸")).toHaveTextContent("사용 중");
  expect(line("Git", "대화형 셸")).not.toHaveTextContent("사용 중");
  expect(inCard("Claude Code").getByText("두 셸이 다른 실행 파일을 가리킵니다.")).toBeInTheDocument();
  expect(inCard("Claude Code").getByText(/^로그인 정보 파일 있음$/)).toBeInTheDocument();
  expect(card("Claude Code")).not.toHaveTextContent("로그인됨");
});

it("tells the three unknown reasons apart and offers no install for them", async () => {
  const unknown = (name: string, reason: "shellNoAnswer" | "versionNoAnswer" | "notChecked") =>
    toolRow(name, { result: "unknown", reason, runs: undefined, version: undefined });
  const { wire } = await showEnv([
    unknown("git", "shellNoAnswer"),
    unknown("node", "versionNoAnswer"),
    unknown("pnpm", "notChecked"),
    toolRow("tmux", { result: "missing", runs: undefined, version: undefined }),
    toolRow("claude", { result: "old", version: "2.1.0", needs: "2.1.300" }),
  ]);
  const texts = {
    Git: "대화형 셸이 5초 안에 답하지 않았습니다. ~/.bashrc에서 오래 걸리는 줄이 있는지 확인해 주세요.",
    "Node.js": "찾았지만 버전을 확인하지 못했습니다.",
    pnpm: "점검이 끝나지 않았습니다. 다시 점검해 주세요.",
  };
  for (const [name, reason] of Object.entries(texts)) {
    expect(inCard(name).getByText("확인하지 못함")).toBeInTheDocument();
    expect(inCard(name).getByText(reason)).toBeInTheDocument();
  }
  expect(inCard("Claude Code").getByText("업데이트 필요")).toBeInTheDocument();
  expect(inCard("Claude Code").getByText("2.1.300 이상이 필요합니다.")).toBeInTheDocument();
  expect(screen.getAllByText("설치되어 있지 않음")).toHaveLength(1);
  expect(inCard("tmux").getByText("설치되어 있지 않음")).toBeInTheDocument();
  await waitFor(() => expect(screen.getAllByRole("button", { name: "도구 설치" })).toHaveLength(2));
  expect(wire.requests("tools.install_command").map((request) => request.params)).toEqual([
    { id: "tool.tmux" },
    { id: "tool.claude" },
  ]);
});

it("shows a problem's text and asks for an install only for tmux", async () => {
  const broken = (name: string) =>
    toolRow(name, { result: "problem" }, { status: "warn", message: `${name} 문제`, fix: `${name} 고치기` });
  const { wire } = await showEnv([broken("docker"), broken("tmux")]);
  for (const text of ["문제 있음", "docker 문제", "docker 고치기"])
    expect(inCard("Docker").getByText(text)).toBeInTheDocument();
  await inCard("tmux").findByRole("button", { name: "도구 설치" });
  expect(wire.requests("tools.install_command").map((request) => request.params)).toEqual([{ id: "tool.tmux" }]);
});

it("checks one tool again and keeps the earlier answer until it comes or when it fails", async () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date(2026, 11, 25, 15, 12));
  const { wire, user, answer } = await showEnv([...claude(), toolRow("git")]);
  await user.click(press("Claude Code", "다시 점검"));
  expect(wire.requests("system.doctor")).toHaveLength(2);
  expect(wire.request("system.doctor", -1).params).toEqual({ only: ["tool.claude", "auth.claude", "hook.claude"] });
  expect(card("Claude Code")).toHaveTextContent("점검 중…");
  expect(card("Claude Code")).toHaveTextContent("2.1.300");
  expect(press("Claude Code", "다시 점검")).toBeDisabled();
  expect(press("Git", "다시 점검")).toBeEnabled();
  expect(card("Git")).not.toHaveTextContent("점검 중…");
  await answer("system.doctor", { checks: [toolRow("claude", { version: "2.2.0", runs: "interactive" })] });
  expect(card("Claude Code")).toHaveTextContent("2.2.0");
  expect(card("Git")).toHaveTextContent("1.0.0");

  vi.setSystemTime(new Date(2026, 11, 25, 16, 0));
  await user.click(press("Git", "다시 점검"));
  await act(async () => wire.refuse("system.doctor", "internal"));
  expect(screen.getByText("다시 점검하지 못했습니다. 15:12의 결과입니다.")).toBeInTheDocument();
  expect(card("Git")).toHaveTextContent("1.0.0");
  expect(card("Claude Code")).toHaveTextContent("2.2.0");
});

it("holds the check buttons while the shell environment is read, then checks everything once", async () => {
  const { wire, user, answer } = await showEnv([toolRow("git")]);
  await user.click(screen.getByRole("button", { name: "셸 환경 다시 읽기" }));
  expect(card("Git")).toHaveTextContent("셸 환경을 읽는 중…");
  expect(press("Git", "다시 점검")).toBeDisabled();
  expect(screen.getByRole("button", { name: "전체 다시 점검" })).toBeDisabled();
  await answer("system.refresh_env", { restarting: false });
  expect(wire.requests("system.doctor")).toHaveLength(2);
  expect(wire.request("system.doctor", -1).params).toEqual({});
  expect(card("Git")).toHaveTextContent("점검 중…");
  await answer("system.doctor", { checks: [toolRow("git")] });
  expect(press("Git", "다시 점검")).toBeEnabled();
  expect(
    screen.getByText("셸 환경 파일을 다시 읽었습니다. 현재 데몬에는 다음 시작부터 적용됩니다."),
  ).toBeInTheDocument();
});

it("checks once when the daemon is connected again", async () => {
  const { wire } = await showEnv([toolRow("git")]);
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests("system.doctor")).toHaveLength(2));
  await act(async () => wire.reply("system.doctor", { checks: [toolRow("git", { version: "2.0.0" })] }));
  await waitFor(() => expect(card("Git")).toHaveTextContent("2.0.0"));
  expect(wire.requests("system.doctor")).toHaveLength(2);
  expect(wire.request("system.doctor", -1).params).toEqual({});
});

it("does not call a check that ended in a restart a failure", async () => {
  const { wire, user } = await showEnv([toolRow("git")]);
  await user.click(screen.getByRole("button", { name: "전체 다시 점검" }));
  await act(async () => wire.refuse("system.doctor", "daemon_restarting"));
  expect(card("Git")).toHaveTextContent("1.0.0");
  expect(card("Git")).not.toHaveTextContent("점검 중…");
  expect(screen.queryByText(/다시 점검하지 못했습니다/)).not.toBeInTheDocument();
});

it("says a support bundle refused by a restart was not run and does not repeat it", async () => {
  const { wire, user } = await showEnv([]);
  await user.click(screen.getByRole("button", { name: "지원 번들" }));
  await act(async () => wire.refuse("tools.support_bundle", "daemon_restarting"));
  expect(screen.getByText("다시 시작하는 중이라 실행하지 않았습니다. 잠시 뒤 다시 시도해 주세요.")).toBeInTheDocument();
  expect(wire.requests("tools.support_bundle")).toHaveLength(1);
});

it("installs only after [실행] and says missing until a check says otherwise", async () => {
  const missing = toolRow("tmux", { result: "missing", runs: undefined, version: undefined });
  const { wire, user, answer } = await showEnv([missing]);
  await user.click(await inCard("tmux").findByRole("button", { name: "도구 설치" }));
  await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "취소" }));
  expect(wire.requests("terminal.create")).toHaveLength(0);
  expect(native.invoke).not.toHaveBeenCalled();
  await user.click(press("tmux", "도구 설치"));
  await user.click(screen.getByRole("button", { name: "실행" }));
  await answer("terminal.create", { id: "install-session", projectId: null });
  expect(await inCard("tmux").findByText("설치가 끝나면 [다시 점검]을 누르세요.")).toBeInTheDocument();
  await user.click(press("tmux", "설치 터미널 열기"));
  expect(native.popout).toHaveBeenLastCalledWith("terminal", "install-session");
  await user.click(press("tmux", "다시 점검"));
  await answer("system.doctor", { checks: [missing] });
  expect(inCard("tmux").getByText("설치되어 있지 않음")).toBeInTheDocument();
  await user.click(press("tmux", "다시 점검"));
  await answer("system.doctor", { checks: [toolRow("tmux")] });
  expect(card("tmux")).not.toHaveTextContent("설치가 끝나면");
});

it("checks the original WSL install only after approval and never repeats it before a fresh list and choice", async () => {
  const { wire, user, answer } = await showEnv([toolRow("tmux", { result: "missing" })]);
  const approve = async (count: number) => {
    await user.click(await inCard("tmux").findByRole("button", { name: "도구 설치" }));
    expect(wire.requests("terminal.create")).toHaveLength(count - 1);
    await user.click(screen.getByRole("button", { name: "실행" }));
    await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(count));
  };
  await approve(1);
  const first = wire.request("terminal.create");
  await act(async () => wire.refuse("terminal.create", "result_unknown"));
  const dialog = await screen.findByRole("dialog", { name: "터미널 열기 결과 확인" });
  expect(dialog).toHaveTextContent("bash -lc 'install'");
  await user.click(within(dialog).getByRole("button", { name: "취소" }));
  expect(native.popout).not.toHaveBeenCalled();
  await approve(2);
  expect(wire.request("terminal.create", -1)).toMatchObject({ type: "lookup", clientRequestId: first.clientRequestId });
  await act(async () => wire.refuse("terminal.create", "result_unknown"));
  const confirm = await screen.findByRole("button", { name: "새 요청으로 열기" });
  expect(confirm).toBeDisabled();
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(2));
  await answer("terminal.list", { rev: "2", items: [] });
  expect(wire.requests("terminal.create")).toHaveLength(2);
  await user.click(confirm);
  const fresh = wire.request("terminal.create", -1);
  expect(fresh).toMatchObject({ type: "request", params: first.params });
  expect(fresh.clientRequestId).not.toBe(first.clientRequestId);
  await answer("terminal.create", { id: "new-install" });
  await waitFor(() => expect(native.popout).toHaveBeenCalledWith("terminal", "new-install"));
  expect(native.invoke).not.toHaveBeenCalled();
});

const codexRow = (version: string, path = "/usr/bin/codex") =>
  toolRow("codex", { login: found(path), interactive: found(path), runs: "interactive", version });
const OLD = "대화에는 Codex 0.180.0 이상이 필요합니다. 지금은 0.179.9입니다.";

it("asks about conversations only on the button", async () => {
  const { wire, user, answer } = await showEnv([codexRow("0.179.9")]);
  await user.click(screen.getByRole("button", { name: "전체 다시 점검" }));
  await answer("system.doctor", { checks: [codexRow("0.179.9")] });
  await user.click(press("Codex", "다시 점검"));
  await answer("system.doctor", { checks: [codexRow("0.179.9")] });
  await user.click(press("Codex", "Codex"));
  expect(inCard("Codex").getByText("도구를 잠깐 실행합니다. 모델은 부르지 않습니다.")).toBeInTheDocument();
  expect(wire.requests("agents.capabilities")).toHaveLength(0);
  await user.click(press("Codex", "대화 기능 확인"));
  expect(wire.requests("agents.capabilities")).toHaveLength(1);
  expect(wire.request("agents.capabilities").params).toEqual({ profile: "codex", fresh: true });
  await answer("agents.capabilities", { state: "ready", models: Array.from({ length: 12 }, () => ({})) });
  expect(inCard("Codex").getByText("대화로 시작할 수 있습니다. 모델 12개")).toBeInTheDocument();
  await user.click(press("Codex", "대화 기능 확인"));
  await answer("agents.capabilities", { state: "ready", models: null });
  expect(inCard("Codex").getByText("대화로 시작할 수 있습니다. 모델 목록은 확인하지 못했습니다.")).toBeInTheDocument();
  await user.click(press("Codex", "대화 기능 확인"));
  await answer("agents.capabilities", { state: "signIn" });
  expect(
    inCard("Codex").getByText(
      "Codex에 로그인하지 않았습니다. 터미널에서 로그인한 뒤 [대화 기능 확인]을 다시 누르세요.",
    ),
  ).toBeInTheDocument();
});

it.each([
  ["a new version", codexRow("0.180.0"), false],
  ["a new path", codexRow("0.179.9", "/opt/codex"), false],
  ["the same tool", codexRow("0.179.9"), true],
])("keeps the answer only while the tool is the one asked about: %s", async (_, next, kept) => {
  const { wire, user, answer } = await showEnv([codexRow("0.179.9")]);
  await user.click(press("Codex", "Codex"));
  await user.click(press("Codex", "대화 기능 확인"));
  await answer("agents.capabilities", { state: "old", version: "0.179.9", needs: "0.180.0" });
  expect(inCard("Codex").getByText(OLD)).toBeInTheDocument();
  await user.click(press("Codex", "다시 점검"));
  await answer("system.doctor", { checks: [next] });
  expect(!!inCard("Codex").queryByText(OLD)).toBe(kept);
  expect(wire.requests("agents.capabilities")).toHaveLength(1);
});

it("does not draw an answer that comes after the tool changed", async () => {
  const { user, answer } = await showEnv([codexRow("0.179.9")]);
  await user.click(press("Codex", "Codex"));
  await user.click(press("Codex", "대화 기능 확인"));
  await user.click(press("Codex", "다시 점검"));
  await answer("system.doctor", { checks: [codexRow("0.180.0")] });
  await answer("agents.capabilities", { state: "old", version: "0.179.9", needs: "0.180.0" });
  expect(inCard("Codex").queryByText(OLD)).not.toBeInTheDocument();
});

it("opens a terminal in the project's folder or at home without typing a command", async () => {
  useCurrentProject.getState().set("a");
  const { user } = await showEnv([toolRow("git")]);
  await user.click(press("Git", "Git"));
  await waitFor(() => expect(card("Git")).toHaveTextContent("터미널을 열 폴더: ~/devbox"));
  await user.click(press("Git", "터미널 열기"));
  expect(native.terminal.mock.calls).toEqual([[{ at: { folder: "/fixture/devbox" } }]]);
  await act(async () => useCurrentProject.getState().set(undefined));
  expect(card("Git")).toHaveTextContent("터미널을 열 폴더: ~");
  await user.click(press("Git", "터미널 열기"));
  expect(native.terminal.mock.calls[1]).toEqual([{ at: "home" }]);
  await user.click(press("Git", "폴더 선택…"));
  expect(native.choose).toHaveBeenCalledOnce();
});

it("opens the new task form with the tool's profile and the agent settings", async () => {
  const navigate = vi.fn();
  const off = registerSettingsNavigation(navigate);
  const { wire, user } = await showEnv([toolRow("agy", { runs: "interactive" }), toolRow("git")]);
  await user.click(press("Git", "Git"));
  expect(inCard("Git").queryByRole("button", { name: "새 에이전트 작업" })).not.toBeInTheDocument();
  expect(inCard("Git").queryByRole("button", { name: "대화 기능 확인" })).not.toBeInTheDocument();
  await user.click(press("Antigravity", "Antigravity"));
  await waitFor(() => expect(press("Antigravity", "새 에이전트 작업")).toBeEnabled());
  await user.click(press("Antigravity", "새 에이전트 작업"));
  expect(useAgentsUi.getState()).toMatchObject({ creating: true, draft: { prompt: "", profile: "antigravity" } });
  await user.click(press("Antigravity", "프로필 설정"));
  expect(useSettingsUi.getState().tab).toBe("agents");
  expect(navigate).toHaveBeenCalledOnce();
  expect(wire.requests("agents.start")).toHaveLength(0);
  off();
});

it("puts favourites first in the order added and ignores an ID no row has", async () => {
  useFavouriteTools.setState({ ids: ["tool.gone"] });
  const { user } = await showEnv([toolRow("git"), toolRow("node"), ...claude(), plainRow("systemd")]);
  await user.click(press("Claude Code", "즐겨찾기"));
  await user.click(press("Node.js", "즐겨찾기"));
  const region = screen.getByRole("region", { name: "환경 점검" });
  const order = [...region.querySelectorAll("h4, article")].map(
    (element) => element.getAttribute("aria-label") ?? element.textContent,
  );
  expect(order).toEqual(["즐겨찾기", "Claude Code", "Node.js", "개발 도구", "Git", "그 밖의 점검"]);
  expect(press("Node.js", "즐겨찾기")).toHaveAttribute("aria-pressed", "true");
});

it("shows one check in both places of the screen", async () => {
  const { wire, user, answer } = await showEnv([toolRow("git")], { screens: 2 });
  const both = () => screen.getAllByRole("article", { name: "Git" });
  await user.click(within(both()[0]!).getByRole("button", { name: "Git 다시 점검" }));
  expect(wire.requests("system.doctor")).toHaveLength(2);
  for (const one of both()) expect(one).toHaveTextContent("점검 중…");
  await answer("system.doctor", { checks: [toolRow("git", { version: "3.0.0" })] });
  for (const one of both()) expect(one).toHaveTextContent("3.0.0");
});

it.each([
  ["agy", "antigravity", "Antigravity", "1.6.3"],
  ["opencode", "opencode", "opencode", "2.6.3"],
])("shows the conversation version on the existing %s card", async (binary, profile, name, needs) => {
  const { wire, user, answer } = await showEnv([toolRow(binary, { runs: "interactive" })]);
  await user.click(press(name, name));
  expect(wire.requests("agents.capabilities")).toHaveLength(0);
  await user.click(press(name, "대화 기능 확인"));
  expect(wire.requests("agents.capabilities")).toHaveLength(1);
  expect(wire.request("agents.capabilities").params).toEqual({ profile, fresh: true });
  await answer("agents.capabilities", { state: "old", version: "1.0.0", needs });
  expect(
    inCard(name).getByText(`대화에는 ${name} ${needs} 이상이 필요합니다. 지금은 1.0.0입니다.`),
  ).toBeInTheDocument();
  await user.click(press(name, "대화 기능 확인"));
  await act(async () => wire.refuse("agents.capabilities", "agents.tool_unavailable"));
  expect(inCard(name).getByText(/실행 파일을 확인하지 못했습니다/)).toBeInTheDocument();
});
