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
async function open(closed = true, folder: string | null | false = "/fixture/worktree", answer = "<b>응답</b>\u202e") {
  const wire = await mountTab({}, chatTask("c", closed ? "closed" : "idle"));
  const past = { carryOn: { state: "ready", alone: false }, before: null, after: [], leaves: { folder } };
  if (closed) {
    await act(async () => wire.reply("agents.past", past));
    fireEvent.click(await screen.findByRole("button", { name }));
  } else {
    await wire.become({ tool: "registered:mine" });
    fireEvent.keyDown(button("대화 메뉴"), { key: "Enter" });
    fireEvent.click(await screen.findByRole("menuitem", { name }));
  }
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(2));
  await act(async () => {
    if (!closed && wire.requests("agents.past").length)
      folder === false ? wire.fail("agents.past") : wire.reply("agents.past", past);
    wire.reply("agents.timeline", {
      ...history,
      items: [...history.items, { position: 2, body: { kind: "answer", text: answer } }],
    });
    wire.reply("agents.changes", { files: [] });
    wire.reply("runtime.runs", { items: [] });
  });
  await screen.findByLabelText("남은 문제");
  return wire;
}

test("no receiver is chosen or probed when cancelled before choosing", async () => {
  const wire = await open();
  expect(button("다음")).toHaveAttribute("aria-disabled", "true");
  expect(screen.getByRole("radio", { name: /Codex/ })).not.toBeChecked();
  fireEvent.click(button("다음"));
  fireEvent.click(button("취소"));
  expect(wire.requests("agents.capabilities")).toHaveLength(0);
  expect(wire.requests("secrets.mask")).toHaveLength(0);
});

async function masked(wire: Awaited<ReturnType<typeof open>>, secret = "none") {
  const original = wire.send.bind(wire);
  const texts: string[] = [];
  wire.send = (frame) => {
    original(frame);
    const request = wire.sent.at(-1)!;
    if (request.method !== "secrets.mask") return;
    const { text } = request.params as { text: string };
    texts.push(text);
    queueMicrotask(() =>
      wire.deliver({
        type: "response",
        id: request.id,
        result: { text: text.replaceAll(secret, "[REDACTED]"), count: Number(text.includes(secret)) },
      }),
    );
  };
  fireEvent.click(screen.getByRole("radio", { name: /Codex/ }));
  fireEvent.click(button("다음"));
  await waitFor(() => expect(useAgentsUi.getState().creating).toBe(true));
  return texts;
}
test.each(["goal", "answer", "left"])(
  "a stored secret across the %s cut is masked before truncation",
  async (field) => {
    const secret = "fixture-private-token-at-the-edge";
    const text = "a".repeat((field === "answer" ? 4096 : 8192) - 20) + secret + "b".repeat(6000);
    const wire = await open(true, null, text);
    if (field === "answer") fireEvent.click(screen.getByRole("checkbox"));
    else fireEvent.change(screen.getByLabelText(field === "goal" ? "목표" : "남은 문제"), { target: { value: text } });
    const texts = await masked(wire, secret);
    expect(texts.some((part) => part.includes(secret))).toBe(true);
    expect(texts.at(-1)).not.toContain("fixture-private");
    expect(useAgentsUi.getState().draft?.prompt).not.toContain("fixture-private");
  },
);
test("a removed folder yields a managed folder", async () => {
  const wire = await open(true, null);
  await masked(wire);
  expect(useAgentsUi.getState().draft).toMatchObject({ kind: "managed", path: "" });
});
test("a failed folder check asks for a choice", async () => {
  const wire = await open(false, false);
  await screen.findByText(/폴더를 확인하지 못했습니다/);
  await masked(wire);
  expect(useAgentsUi.getState().draft).toMatchObject({ kind: "directory", path: "" });
});
test("a_locked_store_stops_it", async () => {
  const wire = await open();
  fireEvent.click(screen.getByRole("radio", { name: /Codex/ }));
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
  fireEvent.click(screen.getByRole("radio", { name: /Codex/ }));
  fireEvent.click(button("다음"));
  expect(wire.requests("secrets.mask")).toHaveLength(0);
  fireEvent.compositionEnd(left);
  expect(answer.parentElement).toHaveTextContent("<b>응답</b>\\u{202e}");
  const texts = await masked(wire, "응답");
  const text = texts.join("\n");
  expect(text).toContain("<b>응답</b>\u202e");
  expect(text).toContain("한");

  await waitFor(() =>
    expect(useAgentsUi.getState().draft).toMatchObject({
      prompt: expect.stringContaining("[REDACTED]"),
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
  fireEvent.click(screen.getByRole("radio", { name: /Codex/ }));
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
