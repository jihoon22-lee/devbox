import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { resetWorkbench } from "../../../workbench/store";
import { ChatHeader } from "../chat/ChatHeader";
import { pictureAdvice } from "../chat/chatText";
import { feedOf } from "../chat/feed";
import { PastBar } from "../chat/PastBar";
import { forgetCheck } from "../chat/recordCheck";
import { forgetWindow } from "../chat/submission";
import { history, mountTab } from "../chat/test-tab";
import { sizedList } from "../chat/testing";
import { forgetChanges } from "../chat/useConfigure";
import { useStartDraft } from "../start/startDraft";
import { chatTask, task } from "../test-fixtures";
import { useAgentsUi } from "../ui";

beforeEach(() => {
  sizedList({ width: 800, height: 600, row: 100 });
  resetWorkbench();
  forgetWindow();
  forgetChanges();
  forgetCheck("c");
  useStartDraft.getState().clear();
  localStorage.clear();
});
afterEach(() => {
  cleanup();
  useAgentsUi.getState().setCreating(false);
});
const name = "다른 도구로 인계";
const button = (name: string) => screen.getByRole("button", { name });
async function open(closed = true) {
  const wire = await mountTab({}, chatTask("c", closed ? "closed" : "idle"));
  if (closed) fireEvent.click(button(name));
  else {
    await wire.become({ tool: "registered:mine" });
    fireEvent.keyDown(button("대화 메뉴"), { key: "Enter" });
    fireEvent.click(await screen.findByRole("menuitem", { name }));
  }
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(2));
  await act(async () => {
    wire.reply("agents.timeline", {
      ...history,
      items: [...history.items, { position: 2, body: { kind: "answer", text: "<b>응답</b>\u202e" } }],
    });
    wire.reply("agents.changes", { files: [] });
    wire.reply("runtime.runs", { items: [] });
  });
  await screen.findByLabelText("남은 문제");
  return wire;
}

test("a_locked_store_stops_it", async () => {
  const wire = await open();
  fireEvent.click(button("다음"));
  await waitFor(() => expect(wire.requests("secrets.mask")).toHaveLength(1));
  expect(wire.request("secrets.mask").params).toMatchObject({ text: expect.not.stringContaining("응답") });
  await act(async () =>
    wire.deliver({ type: "response", id: wire.request("secrets.mask").id, error: { code: "secrets_locked" } }),
  );
  await screen.findByText(/비밀 저장소가 잠겨 있어/);
  expect(useAgentsUi.getState().creating).toBe(false);
  expect(useStartDraft.getState().draft).toBeUndefined();
  expect(wire.requests("agents.start")).toHaveLength(0);
});

test("an open conversation stays open and only masked text reaches the other tool's form", async () => {
  const wire = await open(false);
  const answer = screen.getByRole("checkbox", { name: /응답/ });
  expect(answer).not.toBeChecked();
  fireEvent.click(answer);
  const left = screen.getByLabelText("남은 문제");
  fireEvent.compositionStart(left);
  fireEvent.change(left, { target: { value: "한" } });
  fireEvent.click(button("다음"));
  expect(wire.requests("secrets.mask")).toHaveLength(0);
  fireEvent.compositionEnd(left);
  fireEvent.click(button("다음"));
  await waitFor(() => expect(wire.requests("secrets.mask")).toHaveLength(1));
  const { text } = wire.request("secrets.mask").params as { text: string };
  expect(answer.parentElement).toHaveTextContent("<b>응답</b>\\u{202e}");
  expect(text).toContain("<b>응답</b>\u202e");
  expect(text).toContain("한");
  await act(async () => wire.reply("secrets.mask", { text: "가린 글", count: 1 }));
  await waitFor(() =>
    expect(useAgentsUi.getState().draft).toMatchObject({
      prompt: "가린 글",
      profile: "codex",
      kind: "directory",
      path: "/fixture/worktree",
      handover: { from: "c" },
    }),
  );
  expect(wire.requests("agents.close")).toHaveLength(0);
  expect(wire.requests("agents.start")).toHaveLength(0);
});

test("cancel while masking ignores a late reply", async () => {
  const wire = await open();
  fireEvent.click(button("다음"));
  await waitFor(() => expect(wire.requests("secrets.mask")).toHaveLength(1));
  fireEvent.click(button("취소"));
  await act(async () => wire.reply("secrets.mask", { text: "늦은 글", count: 0 }));
  expect(useAgentsUi.getState().creating).toBe(false);
  expect(wire.requests("agents.start")).toHaveLength(0);
});

test("without_handover_no_button", async () => {
  const wire = await mountTab();
  wire.show(<ChatHeader task={chatTask("c")} feed={feedOf(wire.client, "c")} handover={false} />);
  fireEvent.keyDown(button("대화 메뉴"), { key: "Enter" });
  await screen.findByRole("menuitem", { name: /터미널에서 계속/ });
  expect(screen.queryByText(name)).toBeNull();
  wire.show(<PastBar task={chatTask("c", "closed")} handover={false} />);
  expect(screen.queryByText(name)).toBeNull();
  wire.show(<PastBar task={task("c", "closed")} />);
  expect(screen.queryByText(name)).toBeNull();
  expect(pictureAdvice("앞의 글", false)).toBe("앞의 글");
  expect(pictureAdvice("앞의 글", true)).toMatch(/그때는 \[다른 도구로 인계\]로 새 대화를 시작하세요\.$/);
});
