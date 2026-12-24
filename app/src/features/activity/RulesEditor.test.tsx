import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { afterEach, expect, test } from "vitest";
import { RpcError } from "../../rpc/client";
import { RpcProvider } from "../../rpc/RpcProvider";
import { PaneContext } from "../../workbench/pane";
import { NotesWire } from "../notes/test-wire";
import { RulesEditor } from "./RulesEditor";

afterEach(cleanup);

test("invalid_rules points at the second submitted pattern without discarding drafts", async () => {
  const wire = new NotesWire();
  wire.handlers["activity.rules"] = () => ({
    rev: "1",
    idleThresholdMs: 300000,
    readable: true,
    localOverride: false,
    rules: {
      maskAllTitles: false,
      excludedProcesses: [],
      excludedTitlePatterns: ["secret", "["],
      redactTitlePatterns: [],
    },
  });
  wire.handlers["activity.set_rules"] = () => {
    throw new RpcError("activity.invalid_rules", {
      problems: [{ field: "excludedTitlePatterns", index: 1, problem: "syntax" }],
    });
  };
  render(
    <RpcProvider client={wire.client}>
      <RulesEditor />
    </RpcProvider>,
  );
  const second = await screen.findByRole("textbox", { name: "제목 제외 정규식 2" });
  await userEvent.click(screen.getByRole("button", { name: "개인정보 규칙 저장" }));
  expect(await screen.findByText("정규식 문법을 확인하세요.")).toBeVisible();
  expect(second).toHaveAttribute("aria-invalid", "true");
  expect(within(second.parentElement!).getByRole("alert")).toHaveTextContent("정규식 문법");
  expect(second).toHaveValue("[");
});

const NONE = { maskAllTitles: false, excludedProcesses: [], excludedTitlePatterns: [], redactTitlePatterns: [] };

test("rules the daemon could not read say why recording is off and cannot be saved over", async () => {
  const wire = new NotesWire();
  // `unreadable()` lists: saving them would replace what the user wrote in the file.
  wire.handlers["activity.rules"] = () => ({
    rev: "1",
    idleThresholdMs: 300000,
    readable: false,
    localOverride: false,
    rules: { ...NONE, maskAllTitles: true },
  });
  render(
    <RpcProvider client={wire.client}>
      <RulesEditor />
    </RpcProvider>,
  );
  expect(
    await screen.findByText(
      "설정 파일의 [activity]를 읽지 못해 활동 기록을 껐습니다. 여기서 저장하면 파일에 적은 규칙을 덮어쓰므로 저장할 수 없습니다. 그 파일을 직접 고친 뒤 설정 → 앱 진단 → [다시 설정]을 눌러 주세요.",
    ),
  ).toBeVisible();
  expect(screen.getByRole("button", { name: "개인정보 규칙 저장" })).toBeDisabled();
});

test("a save the daemon refused names the file and what to do", async () => {
  const wire = new NotesWire();
  wire.handlers["activity.rules"] = () => ({
    rev: "1",
    idleThresholdMs: 300000,
    readable: true,
    localOverride: false,
    rules: NONE,
  });
  wire.handlers["activity.set_rules"] = () => {
    throw new RpcError("activity.config_invalid", { file: "/fixture/devbox/config.local.toml" });
  };
  render(
    <RpcProvider client={wire.client}>
      <RulesEditor />
    </RpcProvider>,
  );
  await userEvent.click(await screen.findByRole("button", { name: "개인정보 규칙 저장" }));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "/fixture/devbox/config.local.toml의 [activity]를 읽지 못해 규칙을 저장하지 않았습니다. 그 파일의 [activity]를 직접 고친 뒤 설정 → 앱 진단 → [다시 설정]을 눌러 주세요.",
  );
});

test("warns when config.local.toml overrides activity rules", async () => {
  const wire = new NotesWire();
  wire.handlers["activity.rules"] = () => ({
    rev: "1",
    idleThresholdMs: 300000,
    readable: true,
    localOverride: true,
    rules: NONE,
  });
  render(
    <RpcProvider client={wire.client}>
      <RulesEditor />
    </RpcProvider>,
  );
  expect(await screen.findByText(/config\.local\.toml에 \[activity\]가 있어/)).toBeVisible();
});

/** The screen in a pane that can leave the body and come back, as a tab that is hidden does. */
function pane(client: NotesWire["client"], id: number, screen: ReactNode) {
  const info = { id, key: `page:${id}`, active: true, holdsFocus: () => true };
  return (shown: boolean) => (
    <RpcProvider client={client}>
      {shown && <PaneContext.Provider value={info}>{screen}</PaneContext.Provider>}
    </RpcProvider>
  );
}

test("an edited line stays with its pane, over another window's change, and a late answer drops the draft", async () => {
  const wire = new NotesWire();
  let held = { ...NONE, excludedProcesses: ["old.exe"] };
  let revision = 1;
  // Past the 30 seconds a read stays fresh, so that a screen drawn again reads anew.
  let now = Date.now();
  vi.spyOn(Date, "now").mockImplementation(() => now);
  const later = () => {
    now += 60_000;
  };
  wire.handlers["activity.rules"] = () => ({
    rev: String(revision),
    idleThresholdMs: 300000,
    readable: true,
    localOverride: false,
    rules: held,
  });
  let answer!: () => void;
  wire.handlers["activity.set_rules"] = ({ rules }) =>
    new Promise((resolve) => {
      answer = () => {
        held = rules as typeof NONE & { excludedProcesses: string[] };
        resolve({ rev: String(++revision) });
      };
    });
  const page = pane(wire.client, 9001, <RulesEditor />);
  const view = render(page(true));
  fireEvent.click(await screen.findByRole("button", { name: "제외할 앱 이름 추가" }));
  const line = () => screen.getByRole("textbox", { name: "제외할 앱 이름 2" });
  fireEvent.change(line(), { target: { value: "new.exe" } });
  view.rerender(page(false));
  held = { ...NONE, excludedProcesses: ["other.exe"] };
  revision += 1;
  later();
  view.rerender(page(true));
  await waitFor(() => expect(wire.requests("activity.rules")).toHaveLength(2));
  expect(line()).toHaveValue("new.exe");
  expect(wire.requests("activity.set_rules")).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "개인정보 규칙 저장" }));
  await waitFor(() => expect(wire.requests("activity.set_rules")).toHaveLength(1));
  view.rerender(page(false));
  view.rerender(page(true));
  await act(async () => answer());
  await waitFor(() => expect(line()).toHaveValue("new.exe"));
  // Nothing is left of the draft: what is read from now on is shown.
  held = { ...NONE, excludedProcesses: ["later.exe"] };
  revision += 1;
  later();
  view.rerender(page(false));
  view.rerender(page(true));
  await waitFor(() => expect(screen.getByRole("textbox", { name: "제외할 앱 이름 1" })).toHaveValue("later.exe"));
});
