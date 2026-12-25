import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { trustPreview } from "../../projects/trust-fixtures";
import { emptyForm, openStart, pickTool, radio } from "../start/start-chat";
import { useStartDraft } from "../start/startDraft";
import { chatReady, chatTask } from "../test-fixtures";
import { useAgentsUi } from "../ui";

beforeEach(emptyForm);
afterEach(() => {
  cleanup();
  useAgentsUi.getState().setCreating(false);
});

const yes = () => screen.getByLabelText("이 도구와 위치에 위의 글 전체를 보냅니다");
const send = () => screen.getByRole("button", { name: "확인 후 보내기" });
const input = () => screen.getByLabelText("지시문");
const filled = {
  prompt: "정리한 글",
  profile: "codex",
  kind: "directory" as const,
  path: "/work",
  handover: { from: "c" },
};
const support = chatReady({
  models: [
    { value: "a", label: "모델 A", efforts: ["low", "high"], isDefault: true },
    { value: "b", label: "모델 B", efforts: ["low"], isDefault: false },
  ],
  permissions: [{ value: "ask", label: "묻고 실행", note: "" }],
});
async function open() {
  const result = await openStart(support, filled);
  await waitFor(() => expect(radio("대화")).toBeChecked());
  return result;
}
async function pick(name: string, option: string) {
  await userEvent.click(screen.getByRole("button", { name: new RegExp("^" + name + " ") }));
  await userEvent.click(await screen.findByRole("menuitemradio", { name: option }));
}
test("a_changed_receiver_needs_a_new_yes", async () => {
  const { wire } = await open();
  const agree = () => {
    fireEvent.click(yes());
    expect(send()).not.toHaveAttribute("aria-disabled", "true");
  };
  const blocked = () => {
    expect(yes()).not.toBeChecked();
    expect(send()).toHaveAttribute("aria-disabled", "true");
    fireEvent.click(send());
    fireEvent.keyDown(input(), { key: "Enter", ctrlKey: true });
    fireEvent.keyUp(input(), { key: "Enter" });
    expect(wire.starts()).toHaveLength(0);
  };
  agree();
  await pickTool("Claude Code");
  blocked();
  await pickTool("Codex");
  await waitFor(() => expect(radio("대화")).toBeChecked());
  blocked();
  fireEvent.click(screen.getByText("자세히"));
  agree();
  await pick("모델", "모델 B");
  blocked();
  agree();
  await pick("추론 수준", "낮음 low");
  blocked();
  agree();
  fireEvent.click(screen.getByLabelText("독립 폴더"));
  blocked();
  agree();
  await pick("권한", "묻고 실행");
  blocked();
  agree();
  fireEvent.change(input(), { target: { value: filled.prompt + "!" } });
  blocked();
  agree();
  fireEvent.click(radio("터미널"));
  blocked();
  fireEvent.click(radio("대화"));
  blocked();
});

test("cancel_leaves_nothing", async () => {
  const { wire } = await open();
  fireEvent.change(input(), { target: { value: "수정" } });
  fireEvent.click(yes());
  fireEvent.click(screen.getByRole("button", { name: "취소" }));
  expect(useStartDraft.getState().draft).toBeUndefined();
  expect(wire.starts()).toHaveLength(0);
});

test("a_lost_answer_does_not_start_twice", async () => {
  const { wire } = await open();
  fireEvent.click(yes());
  fireEvent.click(send());
  fireEvent.click(send());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  await act(async () => wire.close());
  await screen.findByText("시작했는지 확인하지 못했습니다. 다시 누르면 먼저 확인합니다.");
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(yes()).toBeChecked();
  await waitFor(() => expect(send()).not.toHaveAttribute("aria-disabled", "true"));
  fireEvent.keyDown(input(), { key: "Enter", ctrlKey: true });
  await waitFor(() => expect(wire.starts()).toHaveLength(2));
  expect(wire.starts()[1]).toEqual(wire.starts()[0]);
  expect(wire.starts()[1]).toMatchObject({
    requestId: expect.any(String),
    prompt: filled.prompt,
    target: { kind: "directory", path: "/work" },
  });
});

test("a secret added in the start form must be reviewed again after masking", async () => {
  const { wire } = await open();
  fireEvent.change(input(), { target: { value: "바뀐 글" } });
  fireEvent.click(yes());
  fireEvent.click(send());
  await waitFor(() => expect(wire.requests("secrets.mask")).toHaveLength(1));
  await act(async () => wire.reply("secrets.mask", { text: "가린 글", count: 1 }));
  await waitFor(() => expect(input()).toHaveValue("가린 글"));
  expect(yes()).not.toBeChecked();
  expect(wire.starts()).toHaveLength(0);
  expect(localStorage.getItem("devbox.startDraft") ?? "").not.toContain("바뀐 글");
  fireEvent.click(yes());
  fireEvent.click(send());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  expect(wire.starts()[0]?.prompt).toBe("가린 글");
});

test("a late start never clears a different draft in storage", async () => {
  const { wire } = await open();
  fireEvent.click(yes());
  fireEvent.click(send());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  const changed = { ...useStartDraft.getState().draft!, prompt: "다른 창에서 쓴 글" };
  const saved = JSON.stringify({ state: { draft: changed }, version: 0 });
  localStorage.setItem("devbox.startDraft", saved);
  await act(async () => wire.reply("agents.start", chatTask("other")));
  expect(localStorage.getItem("devbox.startDraft")).toBe(saved);
});

test("the form rechecks consent after a project trust lookup", async () => {
  const { wire } = await openStart(support, { ...filled, kind: "project", projectId: "a" });
  delete wire.answers["projects.trust_preview"];
  await waitFor(() => expect(radio("대화")).toBeChecked());
  fireEvent.click(yes());
  fireEvent.click(send());
  await waitFor(() => expect(wire.requests("projects.trust_preview")).toHaveLength(1));
  fireEvent.change(input(), { target: { value: "신뢰 확인 중에 바꾼 글" } });
  expect(yes()).not.toBeChecked();
  await act(async () => wire.reply("projects.trust_preview", trustPreview("a", { requiresApproval: false })));
  expect(wire.starts()).toHaveLength(0);
  expect(input()).toHaveValue("신뢰 확인 중에 바꾼 글");
});

test("a_failed_start_keeps_the_text", async () => {
  const { wire, view } = await open();
  fireEvent.click(yes());
  fireEvent.click(send());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  await act(async () => wire.fail("agents.start"));
  await screen.findByText("다시 시도");
  expect(input()).toHaveValue(filled.prompt);
  expect(useStartDraft.getState().draft?.handover).toEqual(filled.handover);
  view.unmount();
  await openStart(support);
  expect(yes()).not.toBeChecked();
  expect(send()).toHaveAttribute("aria-disabled", "true");
});
