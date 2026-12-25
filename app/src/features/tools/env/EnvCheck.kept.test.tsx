import { act, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, vi } from "vitest";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { EnvCheck } from "./EnvCheck";
import { useFavouriteTools } from "./favourites";
import { card, inCard, plainRow, showEnv, toolRow } from "./test-env";

const native = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke }));
beforeEach(() => useFavouriteTools.setState({ ids: [] }));
afterEach(() => vi.restoreAllMocks());

const press = (name: string, button: string) => inCard(name).getByRole("button", { name: `${name} ${button}` });
const notice = () => screen.queryByText(/^다시 점검하지 못했습니다\./);
const two = () => [toolRow("git"), toolRow("node")];

it("keeps a failed full check in view while one card is checked, until a full check succeeds", async () => {
  const { wire, user, answer } = await showEnv(two());
  await user.click(screen.getByRole("button", { name: "전체 다시 점검" }));
  await act(async () => wire.refuse("system.doctor", "internal"));
  await user.click(press("Git", "다시 점검"));
  expect(notice()).toBeInTheDocument();
  await answer("system.doctor", { checks: [toolRow("git", { version: "2.0.0" })] });
  expect(card("Git")).toHaveTextContent("2.0.0");
  expect(notice()).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "전체 다시 점검" }));
  await answer("system.doctor", { checks: two() });
  expect(notice()).not.toBeInTheDocument();
});

it("takes back one card's failure only when that card is checked", async () => {
  const { wire, user, answer } = await showEnv(two());
  await user.click(press("Git", "다시 점검"));
  await act(async () => wire.refuse("system.doctor", "internal"));
  await user.click(press("Node.js", "다시 점검"));
  await answer("system.doctor", { checks: [toolRow("node")] });
  expect(notice()).toBeInTheDocument();
  await user.click(press("Git", "다시 점검"));
  await answer("system.doctor", { checks: [toolRow("git")] });
  expect(notice()).not.toBeInTheDocument();
});

it("shows a refetch that ran by itself and keeps its failure after one card is checked", async () => {
  const { wire, user, answer } = await showEnv(two());
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests("system.doctor")).toHaveLength(2));
  await waitFor(() => expect(card("Git")).toHaveTextContent("점검 중…"));
  expect(press("Git", "다시 점검")).toBeDisabled();
  await act(async () => wire.refuse("system.doctor", "internal"));
  await waitFor(() => expect(notice()).toBeInTheDocument());
  expect(press("Git", "다시 점검")).toBeEnabled();
  await user.click(press("Git", "다시 점검"));
  await answer("system.doctor", { checks: [toolRow("git")] });
  expect(notice()).toBeInTheDocument();
});

const authRow = (name: string, fix: string | null) => ({
  ...plainRow(`auth.${name}`),
  ...(fix ? { status: "warn" as const, fix } : {}),
});

it.each([
  ["signedOut", "gh auth login으로 로그인 상태를 확인하세요", "정상 · 로그인 필요"],
  ["notChecked", "GitHub CLI를 업데이트해 주세요", "정상 · 로그인 상태를 확인하지 못함"],
  ["signedIn", null, "정상"],
] as const)("says what the sign-in needs without opening a %s card", async (signIn, fix, state) => {
  const { user } = await showEnv([toolRow("gh", { signIn }), authRow("gh", fix)]);
  expect(inCard("GitHub CLI").getByText(state)).toBeInTheDocument();
  await user.click(inCard("GitHub CLI").getByRole("button", { name: "GitHub CLI" }));
  if (fix) expect(inCard("GitHub CLI").getByText(fix)).toBeInTheDocument();
  else expect(card("GitHub CLI")).not.toHaveTextContent("gh auth login");
});

it("does not call a missing sign-in file a needed sign-in", async () => {
  await showEnv([toolRow("claude", { signIn: "noFile" }), authRow("claude", "CLI에서 확인하세요")]);
  expect(inCard("Claude Code").getByText("정상 · 로그인 정보 파일 없음")).toBeInTheDocument();
});

it("offers no install for a tmux that only the interactive shell has", async () => {
  const { wire } = await showEnv([toolRow("tmux", { result: "problem", runs: undefined })]);
  expect(inCard("tmux").getByText("문제 있음")).toBeInTheDocument();
  expect(wire.requests("tools.install_command")).toHaveLength(0);
});

it("keeps the focus on [즐겨찾기] when the card moves", async () => {
  // A browser drops the focus of a node that is moved; jsdom keeps it.
  let dropped = 0;
  for (const method of ["insertBefore", "appendChild"] as const) {
    const move = Node.prototype[method] as (this: Node, ...args: Node[]) => Node;
    vi.spyOn(Node.prototype, method).mockImplementation(function (this: Node, ...args: unknown[]) {
      const [node] = args as Node[];
      const active = document.activeElement;
      if (node?.isConnected && active instanceof HTMLElement && node.contains(active)) {
        dropped += 1;
        active.blur();
      }
      return move.apply(this, args as Node[]) as never;
    });
  }
  const { user } = await showEnv([...two(), toolRow("claude")]);
  for (const name of ["Claude Code", "Node.js", "Claude Code", "Node.js"]) {
    await user.click(press(name, "즐겨찾기"));
    expect(press(name, "즐겨찾기")).toHaveFocus();
  }
  // Some of those moves carried the focused button, so the check above means something.
  expect(dropped).toBeGreaterThan(0);
});

it("reads the state once", async () => {
  await showEnv([toolRow("git")]);
  expect(within(card("Git")).queryByRole("img")).not.toBeInTheDocument();
});

it("keeps each tool's last success and its warning on quick remount", async () => {
  const now = vi.spyOn(Date, "now").mockReturnValue(new Date(2026, 11, 26, 12, 0, 50).getTime());
  const { wire, view, user, answer } = await showEnv(two());
  for (const [name, id, minute, second] of [
    ["Git", "git", 0, 55],
    ["Node.js", "node", 1, 1],
  ] as const) {
    now.mockReturnValue(new Date(2026, 11, 26, 12, minute, second).getTime());
    await user.click(press(name, "다시 점검"));
    await answer("system.doctor", { checks: [toolRow(id)] });
    await user.click(press(name, "다시 점검"));
    await act(async () => wire.refuse("system.doctor", "internal"));
  }

  view.rerender(<RpcProvider client={wire.client}>{null}</RpcProvider>);
  view.rerender(
    <RpcProvider client={wire.client}>
      <EnvCheck />
    </RpcProvider>,
  );
  expect(card("Git")).toHaveTextContent("12:00");
  expect(card("Node.js")).toHaveTextContent("12:01");
  expect(wire.requests("system.doctor")).toHaveLength(5);
});
