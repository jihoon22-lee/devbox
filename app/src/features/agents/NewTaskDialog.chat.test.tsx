import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ChatSupport } from "../../rpc/gen/rpc";
import { projects } from "../projects/test-wire";
import { fakeClock } from "./chat/test-layout";
import { emptyForm, openStart, pickProject, radio, startButton } from "./start/start-chat";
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

test("a start held for the answer is dropped by a failed question and by a change of mode", async () => {
  const { wire } = await openStart(null);
  await userEvent.type(instruction(), "고쳐 줘");
  await userEvent.click(startButton());
  await act(async () => wire.fail("agents.capabilities"));
  await waitFor(() => expect(radio("터미널")).toBeChecked());
  expect(startButton()).toBeEnabled();
  expect(wire.requests("agents.start")).toHaveLength(0);

  await userEvent.click(screen.getByRole("button", { name: "다시 확인" }));
  await userEvent.click(startButton());
  expect(instruction()).toHaveAttribute("readonly");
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
  const { later } = fakeClock();
  const { wire } = await openStart(chatReady());
  await waitFor(() => expect(radio("대화")).toBeChecked());
  await userEvent.type(instruction(), "고쳐 줘");
  fireEvent.click(startButton());
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  await act(async () => wire.deliver({ type: "response", id: wire.request("agents.start").id, error: folderTrust }));
  const button = await screen.findByRole("button", { name: answer });
  await later();
  await userEvent.click(button);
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
  // What [터미널에서 새로 시작] fills (`StatusLine`).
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

type Opened = Awaited<ReturnType<typeof openStart>>;
/** Presses [시작] and loses the connection before the daemon answers. */
async function startAndLose({ wire }: Opened) {
  await userEvent.type(instruction(), "고쳐 줘");
  await userEvent.click(startButton());
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  await act(async () => wire.close());
  await screen.findByText(/시작했는지 확인하지 못했습니다/);
}
/** The daemon is back, and the tool is answered about anew. */
async function reconnect({ wire }: Opened, support: ChatSupport) {
  const asked = wire.requests("agents.capabilities").length;
  wire.capabilities = support;
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests("agents.capabilities").length).toBeGreaterThan(asked));
  await waitFor(() => expect(startButton()).toBeEnabled());
}
/** The list the daemon now has lacks project b. */
async function removeProjectB({ wire }: Pick<Opened, "wire">) {
  const sub = wire.sent.filter((m) => m.topic === "projects.changed").at(-1)!;
  const lists = wire.requests("projects.list").length;
  await act(async () => wire.deliver({ type: "event", subId: sub.id, rev: "3", payload: { rev: "3" } }));
  await waitFor(() => expect(wire.requests("projects.list").length).toBeGreaterThan(lists));
  await act(async () => wire.reply("projects.list", { rev: "3", items: [projects[0]] }));
}
/** The page is closed: only what was stored is left. */
async function leave({ view }: Opened) {
  view.unmount();
  useAgentsUi.getState().setCreating(false);
  const saved = localStorage.getItem("devbox.startDraft")!;
  useStartDraft.setState({ draft: undefined });
  localStorage.setItem("devbox.startDraft", saved);
  await act(async () => useStartDraft.persist.rehydrate());
}
/** The same page opened again. */
async function reload(left: Opened, support: ChatSupport) {
  await leave(left);
  const opened = await openStart(support);
  await waitFor(() => expect(startButton()).toBeEnabled());
  return opened;
}

const changed: [string, ChatSupport | null, ChatSupport][] = [
  ["a failed question, then a tool that is ready", null, chatReady()],
  ["a tool that was ready, then signed out", chatReady(), { state: "signIn" }],
];
describe.each(changed)("a_retry_after_a_lost_answer_is_the_same_request: %s", (_, before, after) => {
  async function lost() {
    const opened = await openStart(before);
    if (!before) await act(async () => opened.wire.fail("agents.capabilities"));
    await waitFor(() => expect(radio(before ? "대화" : "터미널")).toBeChecked());
    await startAndLose(opened);
    return opened;
  }

  test("after the connection is back", async () => {
    const opened = await lost();
    const first = opened.wire.starts()[0];
    await reconnect(opened, after);
    await userEvent.click(startButton());
    await waitFor(() => expect(opened.wire.starts()).toHaveLength(2));
    expect(opened.wire.starts()[1]).toEqual(first);
  });

  test("after a reload", async () => {
    const opened = await lost();
    const first = opened.wire.starts()[0];
    const again = await reload(opened, after);
    await userEvent.click(startButton());
    await waitFor(() => expect(again.wire.starts()).toHaveLength(1));
    expect(again.wire.starts()[0]).toEqual(first);
  });
});

test("a change of the form lets go of the way that was sent", async () => {
  const opened = await openStart(chatReady());
  await waitFor(() => expect(radio("대화")).toBeChecked());
  await startAndLose(opened);
  await reconnect(opened, { state: "unsupported" });
  expect(radio("대화")).toBeChecked();
  await userEvent.type(instruction(), " 더");
  await waitFor(() => expect(radio("터미널")).toBeChecked());
});

test("an answered refusal lets go of the way that was sent", async () => {
  const { wire } = await openStart(chatReady());
  await waitFor(() => expect(radio("대화")).toBeChecked());
  await userEvent.type(instruction(), "고쳐 줘");
  await userEvent.click(startButton());
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  expect(useStartDraft.getState().draft?.sent).toBe("chat");
  await act(async () => wire.fail("agents.start"));
  expect(useStartDraft.getState().draft?.sent).toBeUndefined();
  expect(useStartDraft.getState().draft?.mode).toBeUndefined();
});

const terminalOnly: ChatSupport = { state: "unsupported" };

test("a filled way is dropped when the project brings another tool", async () => {
  localStorage.setItem("devbox.newTask.lastProfile.a", "claude");
  localStorage.setItem("devbox.newTask.lastProfile.b", "codex");
  const { wire } = await openStart(null, repeatDraft({ ...chatTask("c", "closed"), projectId: "a" }));
  await act(async () => wire.reply("agents.capabilities", chatReady()));
  await pickProject("family");
  await waitFor(() => expect(wire.requests("agents.capabilities")).toHaveLength(2));
  await act(async () => wire.reply("agents.capabilities", terminalOnly));
  await waitFor(() => expect(radio("터미널")).toBeChecked());
  expect(startButton()).toBeEnabled();
});

test("a way that was only filled waits for the tool's answer", async () => {
  const { wire } = await openStart(null, repeatDraft({ ...chatTask("c", "closed"), prompt: "p" }));
  await userEvent.click(startButton());
  expect(wire.requests("agents.start")).toHaveLength(0);
  await act(async () => wire.reply("agents.capabilities", terminalOnly));
  await screen.findByText(/아직 터미널로만 시작할 수 있습니다/);
  expect(radio("대화")).toBeChecked();
  expect(startButton()).toBeDisabled();
  expect(wire.requests("agents.start")).toHaveLength(0);
});

test("a retry keeps the link of a project that was removed since", async () => {
  const { wire } = await openStart(chatReady(), { prompt: "", kind: "managed", projectId: "b" });
  await waitFor(() => expect(radio("대화")).toBeChecked());
  await startAndLose({ wire } as Opened);
  await reconnect({ wire } as Opened, chatReady());
  await removeProjectB({ wire });
  await userEvent.click(startButton());
  await waitFor(() => expect(wire.starts()).toHaveLength(2));
  expect(wire.starts()[1]).toEqual(wire.starts()[0]);
  expect(wire.starts()[1]).toMatchObject({ target: { kind: "managed", projectId: "b" } });
});

test("a terminal that was filled does not wait for the tool's answer", async () => {
  const { wire } = await openStart(null, repeatDraft({ ...task("a", "closed"), prompt: "p" }));
  await userEvent.click(startButton());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  expect(wire.starts()[0]).toMatchObject({ mode: "cli", prompt: "p" });
});

test.each(["project", "worktree"] as const)(
  "a retry of a start in a project that was removed since is the same request: %s",
  async (kind) => {
    const opened = await openStart(chatReady(), { prompt: "", kind, projectId: "b" });
    const { wire } = opened;
    await waitFor(() => expect(radio("대화")).toBeChecked());
    await startAndLose(opened);
    await reconnect(opened, chatReady());
    await removeProjectB(opened);
    await screen.findByText("초안의 프로젝트가 목록에 없습니다.");
    expect(startButton()).toBeEnabled();
    await userEvent.click(startButton());
    await waitFor(() => expect(wire.starts()).toHaveLength(2));
    expect(wire.starts()[1]).toEqual(wire.starts()[0]);
    // The request never arrived, and the daemon says so: nothing is left to start in.
    await act(async () => wire.fail("agents.start"));
    await waitFor(() => expect(startButton()).toBeDisabled());
  },
);

test("a project is not taken for removed before the list is read", async () => {
  const opened = await openStart(chatReady(), { prompt: "", kind: "project", projectId: "b" });
  await waitFor(() => expect(radio("대화")).toBeChecked());
  await startAndLose(opened);
  await leave(opened);
  const { wire } = await openStart(chatReady(), undefined, false);
  // The tools are read and the tool has answered: only the projects are missing.
  await screen.findByText("Devbox에서 지시하고 답을 봅니다.");
  expect(startButton()).toBeDisabled();
  await act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
  await userEvent.click(startButton());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  expect(wire.requests("projects.trust_preview")).toHaveLength(1);
  expect(wire.starts()[0]).toEqual(opened.wire.starts()[0]);
});

test("only the number that was refused is left at the next change", async () => {
  const reused = { code: "agents.request_reused", detail: { title: "이미 있는 작업" } };
  const { wire } = await openStart(chatReady());
  const refuse = () =>
    act(async () => wire.deliver({ type: "response", id: wire.request("agents.start", -1).id, error: reused }));
  const press = async (count: number) => {
    await userEvent.click(startButton());
    await waitFor(() => expect(wire.starts()).toHaveLength(count));
    return wire.starts()[count - 1]!.requestId;
  };
  await waitFor(() => expect(radio("대화")).toBeChecked());
  await userEvent.type(instruction(), "하나");
  const first = await press(1);
  await refuse();
  // The second request still owns the form. A change after its refusal gets the new number.
  expect(await press(2)).toBe(first);
  await userEvent.type(instruction(), " 둘");
  expect(instruction()).toHaveValue("하나");
  await refuse();
  await userEvent.type(instruction(), " 둘");
  const second = await press(3);
  expect(second).not.toBe(first);
  await act(async () => wire.fail("agents.start"));
  await userEvent.type(instruction(), " 셋");
  expect(await press(4)).toBe(second);
});
