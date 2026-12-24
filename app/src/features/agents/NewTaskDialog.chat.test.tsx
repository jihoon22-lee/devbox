import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { emptyForm, openStart, radio, startButton } from "./start/start-chat";
import { useStartDraft } from "./start/startDraft";
import { chatReady, chatTask, task } from "./test-fixtures";
import { repeatDraft, useAgentsUi } from "./ui";

beforeEach(emptyForm);
afterEach(() => useAgentsUi.getState().setCreating(false));

const instruction = () => screen.getByLabelText("지시문");

test("a start carries the chosen way", async () => {
  const { wire } = await openStart(chatReady());
  await waitFor(() => expect(radio("대화")).toBeChecked());
  await userEvent.type(instruction(), "고쳐 줘");
  await userEvent.click(startButton());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  expect(wire.starts()[0]).toMatchObject({ mode: "chat", prompt: "고쳐 줘" });
  expect(wire.starts()[0]).not.toHaveProperty("settings");
});

test("a_start_pressed_while_asking_waits", async () => {
  const { wire, view } = await openStart(null);
  await userEvent.type(instruction(), "고쳐 줘");
  await userEvent.click(startButton());
  expect(screen.getByRole("button", { name: "시작 중…" })).toBeDisabled();
  expect(wire.requests("agents.start")).toHaveLength(0);
  await act(async () => wire.reply("agents.capabilities", { state: "unsupported" }));
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  expect(wire.starts()[0]).toMatchObject({ mode: "cli" });
  view.unmount();

  emptyForm();
  const second = await openStart(null);
  await userEvent.type(instruction(), "고쳐 줘");
  await userEvent.click(startButton());
  await act(async () => second.wire.reply("agents.capabilities", { state: "signIn" }));
  expect(await screen.findByText(/로그인하지 않았습니다/)).toBeInTheDocument();
  expect(startButton()).toBeDisabled();
  expect(second.wire.requests("agents.start")).toHaveLength(0);
});

test("a start held for the answer is dropped by a failed question and by a change of the form", async () => {
  const { wire } = await openStart(null);
  await userEvent.type(instruction(), "고쳐 줘");
  await userEvent.click(startButton());
  await act(async () => wire.fail("agents.capabilities"));
  await waitFor(() => expect(radio("터미널")).toBeChecked());
  expect(startButton()).toBeEnabled();
  expect(wire.requests("agents.start")).toHaveLength(0);

  await userEvent.click(screen.getByRole("button", { name: "다시 확인" }));
  await userEvent.click(startButton());
  await userEvent.type(instruction(), " 더");
  expect(startButton()).toBeEnabled();
  await act(async () => wire.reply("agents.capabilities", chatReady()));
  await waitFor(() => expect(radio("대화")).toBeChecked());
  expect(wire.requests("agents.start")).toHaveLength(0);
});

test("a way chosen by hand does not wait for the answer", async () => {
  const { wire } = await openStart(null);
  await userEvent.type(instruction(), "고쳐 줘");
  await userEvent.click(radio("대화"));
  await userEvent.click(startButton());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  expect(wire.starts()[0]).toMatchObject({ mode: "chat" });
});

const folderTrust = {
  code: "agents.folder_trust",
  detail: {
    folder: "/fixture/devbox",
    files: [".codex/config.toml"],
    more: 0,
    digest: "d1",
    without: true,
    note: null,
  },
};

test.each([["설정 없이 시작"], ["취소"]])("a folder with tool settings is asked about: [%s]", async (answer) => {
  const { wire } = await openStart(chatReady());
  await waitFor(() => expect(radio("대화")).toBeChecked());
  await userEvent.type(instruction(), "고쳐 줘");
  fireEvent.click(startButton());
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  await act(async () => wire.deliver({ type: "response", id: wire.request("agents.start").id, error: folderTrust }));
  await userEvent.click(await screen.findByRole("button", { name: answer }));
  if (answer === "취소") {
    await waitFor(() => expect(startButton()).toBeEnabled());
    expect(wire.requests("agents.start")).toHaveLength(1);
    expect(instruction()).toHaveValue("고쳐 줘");
    expect(screen.getByRole("alert")).toHaveTextContent("이 폴더에 도구 설정 파일이 있습니다");
    return;
  }
  await waitFor(() => expect(wire.starts()).toHaveLength(2));
  expect(wire.starts()[1]).toEqual({ ...wire.starts()[0], trust: { digest: "d1", answer: "without" } });
});

test.each([
  ["[같은 지시로 새 작업] on a closed conversation", repeatDraft({ ...chatTask("c", "closed"), prompt: "p" }), "대화"],
  ["[같은 지시로 새 작업] on a terminal task", repeatDraft(task("a", "closed")), "터미널"],
  // What [터미널에서 새로 시작] fills (`ProcessLine`).
  [
    "[터미널에서 새로 시작]",
    { prompt: "p", profile: "claude", mode: "cli", kind: "project", projectId: "a" },
    "터미널",
  ],
] as const)("%s fills the way of running", async (_, draft, way) => {
  // The tool's answer alone would choose the other way.
  const rights = way === "대화";
  await openStart(chatReady(rights ? { ignored: [{ name: "--sandbox", rights: true }] } : {}), draft);
  // The answer is in: it did not change what was filled.
  await screen.findByText(rights ? "Devbox에서 지시하고 답을 봅니다." : "도구의 터미널 화면에서 직접 씁니다.");
  expect(radio(way)).toBeChecked();
  expect(useStartDraft.getState().draft).toBeUndefined();
});
