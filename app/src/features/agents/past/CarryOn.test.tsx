import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { type CarryOn, type ChatConversation } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { useToasts } from "../../../ui";
import { resetWorkbench } from "../../../workbench/store";
import { ProjectWire } from "../../projects/test-wire";
import { partsOf, useParts } from "../chat/parts/parts";
import { addFiles, uploadsOf } from "../chat/parts/upload";
import { forgetCheck } from "../chat/recordCheck";
import { forgetWindow } from "../chat/submission";
import { mountTab } from "../chat/test-tab";
import { sizedList } from "../chat/testing";
import { forgetChanges } from "../chat/useConfigure";
import { draftOf, useDrafts } from "../detail/drafts";
import { forget } from "../history/useForget";
import type { AgentTask } from "../model";
import { NewTaskDialog } from "../NewTaskDialog";
import { rememberChoice } from "../start/choices";
import { useStartDraft } from "../start/startDraft";
import { chatReady, chatTask, conversation, profiles } from "../test-fixtures";
import { useAgentsUi } from "../ui";

beforeEach(async () => {
  sizedList({ width: 800, height: 600, row: 100 });
  resetWorkbench();
  forgetWindow();
  useParts.setState({ parts: {} });
  forgetCheck("c");
  forgetChanges();
  useStartDraft.getState().clear();
  useDrafts.setState({ revisions: {}, added: {} });
  localStorage.clear();
  // Reset the synchronized revision together with its text, as a fresh window does.
  await useDrafts.persist.rehydrate();
});
afterEach(() => {
  cleanup();
  useAgentsUi.getState().setCreating(false);
});
const permissions = [
  { value: "read-only", label: "읽기만", note: "" },
  { value: "full", label: "모두 허용", note: "" },
];
const ready = { state: "ready", alone: false } as const;
const button = (name: string) => screen.getByRole("button", { name });
async function past(carryOn: CarryOn = ready, chat: Partial<ChatConversation> = {}, over: Partial<AgentTask> = {}) {
  const wire = await mountTab(
    { tool: "codex", permissions, ...chat },
    { ...chatTask("c", "closed"), profile: "codex", ...over },
  );
  expect(screen.queryByText("이어서 하기")).toBeNull();
  await act(async () => wire.reply("agents.past", { carryOn, before: null, after: [], leaves: {} }));
  return wire;
}

test.each<[CarryOn, string]>([
  [ready, "이어서 하기"],
  [{ state: "held", task: { id: "other", closed: false, title: "제목\u202e" } }, "그 작업으로 가기"],
  [{ state: "no", reason: "running" }, "터미널에서 Codex가 아직 실행 중입니다. 그 프로그램을 끝낸 뒤 이어서 하세요."],
])("carry_on_shows_one_thing", async (state, text) => {
  await past(state);
  await screen.findByText(text);
  if (state.state === "held") expect(screen.getByText(/이미 이어서 하고 있습니다/)).toHaveTextContent("제목\\u{202e}");
  if (state.state !== "ready") expect(screen.queryByText("이어서 하기")).toBeNull();
  if (state.state !== "held") expect(screen.queryByText("그 작업으로 가기")).toBeNull();
});

async function open(chat: Partial<ChatConversation> = {}, over: Partial<AgentTask> = {}, alone = false) {
  const wire = await past({ state: "ready", alone }, chat, over);
  wire.capabilities = chatReady({ permissions, models: null });
  fireEvent.click(await screen.findByRole("button", { name: "이어서 하기" }));
  const created = vi.fn();
  const closed = vi.fn();
  wire.show(<NewTaskDialog open onCreated={created} onOpenChange={closed} />);
  await waitFor(() => expect(wire.requests("agents.capabilities").length).toBeGreaterThan(0));
  if (wire.requests("agents.get").length)
    await act(async () => wire.reply("agents.get", { ...chatTask("c", "closed"), profile: "codex", ...over }));
  await screen.findByText("앞의 대화와 같은 도구와 폴더에서 이어집니다.");
  return { wire, created, closed };
}

test("an unknown resume default names the earlier value for comparison", async () => {
  await open({ reported: { model: "before", effort: "high" } });
  await userEvent.click(screen.getByRole("button", { name: /모델 before/ }));
  await userEvent.click(await screen.findByRole("menuitemradio", { name: /도구 설정대로/ }));
  expect(await screen.findByText(/앞의 모델.*before/)).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: /추론 수준 높음/ }));
  await userEvent.click(await screen.findByRole("menuitemradio", { name: /도구 설정대로/ }));
  expect(await screen.findByText(/앞의 추론 수준.*high/)).toBeVisible();
});

test.each(permissions)("a_permission_is_said_and_not_inherited", async ({ value, label }) => {
  rememberChoice(undefined, "codex", { mode: "cli", model: "last", permission: "full" });
  const saved = localStorage.getItem("devbox.startChoices");
  const { wire } = await open({
    chosen: { permission: value, model: "choice", effort: "high" },
    reported: { model: "reported" },
  });
  expect(screen.getByText("앞의 대화에서는 " + label + "이었습니다.")).toBeVisible();
  expect(screen.getByRole("button", { name: /권한 도구 설정대로/ })).toBeVisible();
  expect(screen.queryByRole("combobox", { name: "도구" })).toBeNull();
  fireEvent.click(button("시작"));
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  expect(wire.request("agents.start").params).toMatchObject({
    profile: "codex",
    mode: "chat",
    settings: { model: "reported", effort: "high" },
  });
  expect(wire.request("agents.start").params).not.toHaveProperty("settings.permission");
  await act(async () => wire.reply("agents.start", chatTask("new")));
  expect(localStorage.getItem("devbox.startChoices")).toBe(saved);
});

test("a_held_conversation_keeps_the_typed_text", async () => {
  const { wire, created, closed } = await open();
  const input = screen.getByLabelText("지시문");
  fireEvent.change(input, { target: { value: "이어 쓴 글" } });
  fireEvent.click(button("시작"));
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  act(() => useDrafts.getState().set("other", "앞서 쓴 글"));
  useParts.getState().change("other", (now) => ({
    ...now,
    images: [{ id: "one", name: "a", mime: "image/png", size: 1 }],
    quotes: [{ id: "q", atMs: 1, source: { kind: "file", path: "f" }, text: "인용", masked: 0, note: "의견" }],
  }));
  const before = partsOf("other");
  addFiles(wire.client, chatTask("other"), conversation("other").features, [new File(["대기"], "a.txt")]);
  await waitFor(() => expect(uploadsOf("other")[0]?.text).toBe("대기"));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.start").id,
      error: { code: "agents.conversation_held", detail: { task: "other", title: "다른 작업" } },
    }),
  );
  await waitFor(() => expect(created).toHaveBeenCalledWith("other"));
  expect(closed).toHaveBeenCalledWith(false);
  expect(draftOf("other").text).toBe("앞서 쓴 글\n\n이어 쓴 글");
  expect(partsOf("other")).toEqual(before);
  expect(uploadsOf("other")[0]?.text).toBe("대기");
  expect(partsOf("c").quotes).toHaveLength(0);
  expect(JSON.stringify(useToasts.getState())).toContain("다른 창에서 먼저 이어서 하고 있어 그 작업을 열었습니다.");
});

test.each(["queued", "unavailable", "quota"])(
  "a held conversation checks the locked draft before closing (%s)",
  async (mode) => {
    const { wire, created } = await open();
    expect(draftOf("other").text).toBe("");
    expect(useDrafts.getState().stamps.other).toBeUndefined();
    fireEvent.change(screen.getByLabelText("지시문"), { target: { value: "이어 쓴 글" } });
    fireEvent.click(button("시작"));
    await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
    const name = "devbox.agentDrafts";
    const write = Storage.prototype.setItem;
    let release!: () => void;
    const held = navigator.locks.request(
      name,
      () =>
        new Promise<void>((resolve) => {
          release = resolve;
        }),
    );
    const peer = navigator.locks.request(name, () => {
      write.call(
        localStorage,
        name,
        JSON.stringify({ state: { text: { other: "먼저 쓴 글" }, marks: {} }, version: 0 }),
      );
    });
    if (mode === "unavailable") vi.spyOn(navigator.locks, "request").mockRejectedValueOnce(new Error("unavailable"));
    if (mode === "quota")
      vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
        if (key === name) throw new Error("quota");
        write.call(this, key, value);
      });
    try {
      await act(async () =>
        wire.deliver({
          type: "response",
          id: wire.request("agents.start").id,
          error: { code: "agents.conversation_held", detail: { task: "other", title: "다른 작업" } },
        }),
      );
    } finally {
      await act(async () => {
        release();
        await Promise.all([held, peer]);
        await navigator.locks.request(name, () => {});
      });
      vi.restoreAllMocks();
    }
    const saved = JSON.parse(localStorage.getItem(name)!).state.text.other;
    if (mode === "queued") {
      expect(created).toHaveBeenCalledWith("other");
      expect(saved).toBe("먼저 쓴 글\n\n이어 쓴 글");
    } else {
      expect(created).not.toHaveBeenCalled();
      expect(useStartDraft.getState().draft?.prompt).toBe("이어 쓴 글");
      expect(saved).toBe("먼저 쓴 글");
      expect(draftOf("other").text).toBe("");
    }
  },
);

test("another window's newer start draft survives a late refusal", async () => {
  const { wire } = await open();
  const input = screen.getByLabelText("지시문");
  fireEvent.change(input, { target: { value: "이 창의 초안" } });
  fireEvent.click(button("시작"));
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  const written = useStartDraft.getState().draft!;
  act(() => useStartDraft.getState().save({ ...written, prompt: "다른 창의 초안", sent: undefined }));
  await act(async () => wire.fail("agents.start"));
  await screen.findByText("다시 시도");
  expect(input).toHaveValue("이 창의 초안");
  expect(useStartDraft.getState().draft?.prompt).toBe("다른 창의 초안");
});

test("a saved draft asks before replacement and a missing profile has no substitute", async () => {
  const wire = await past(ready, {}, { profile: "removed" });
  useStartDraft.getState().save({
    requestId: "old",
    kind: "directory",
    prompt: "쓰던 글",
    path: "/old",
    profile: "claude",
    projectId: null,
    title: "",
    baseBranch: "",
    branch: null,
  });
  fireEvent.click(await screen.findByRole("button", { name: "이어서 하기" }));
  wire.show(<NewTaskDialog open onCreated={vi.fn()} onOpenChange={vi.fn()} />);
  expect(screen.getByText("쓰던 초안을 바꿀까요?")).toBeVisible();
  expect(useStartDraft.getState().draft?.prompt).toBe("쓰던 글");
  fireEvent.click(button("바꾸기"));
  await screen.findByText("도구를 찾을 수 없습니다.");
  expect(button("시작")).toHaveAttribute("aria-disabled", "true");
  fireEvent.click(button("시작"));
  expect(wire.requests("agents.start")).toHaveLength(0);
});

test("a daemon question also needs a fresh yes", async () => {
  const { wire } = await open();
  fireEvent.click(button("시작"));
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.start").id,
      error: { code: "agents.confirm_alone", detail: {} },
    }),
  );
  fireEvent.click(await screen.findByRole("button", { name: "닫았습니다. 이어서 하기" }));
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(2));
  expect(wire.request("agents.start", 1).params).toEqual({
    ...(wire.request("agents.start").params as object),
    target: { kind: "past", task: "c", alone: true },
  });
});

test.each(["write", "start", "replace"] as const)(
  "a new draft after an empty opening asks before %s",
  async (action) => {
    const { wire } = await open();
    const input = screen.getByLabelText("지시문");
    const newer = {
      requestId: "other",
      kind: "directory",
      path: "/other",
      projectId: null,
      profile: "claude",
      prompt: "다른 창에서 쓴 글",
      title: "다른 제목",
      baseBranch: "",
      branch: null,
    };
    const raw = JSON.stringify({ state: { draft: newer }, version: 0 });
    localStorage.setItem("devbox.startDraft", raw);
    if (action === "write") fireEvent.change(input, { target: { value: "내가 쓴 글" } });
    else fireEvent.click(button("시작"));
    await screen.findByText("쓰던 초안을 바꿀까요?");
    expect(wire.requests("agents.start")).toHaveLength(0);
    expect(localStorage.getItem("devbox.startDraft")).toBe(raw);
    if (action === "start") {
      fireEvent.click(button("초안 열기"));
      expect(screen.getByLabelText("지시문")).toHaveValue(newer.prompt);
    } else {
      fireEvent.click(button("바꾸기"));
      expect(useStartDraft.getState().draft?.past?.task).toBe("c");
      if (action === "write") expect(input).toHaveValue("내가 쓴 글");
      fireEvent.click(button("시작"));
      await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
    }
  },
);

test("a_moved_task_carries_on_as_a_conversation", async () => {
  const { wire } = await open({}, { mode: "cli", wasChat: true });
  fireEvent.click(button("시작"));
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  expect(wire.request("agents.start").params).toMatchObject({
    mode: "chat",
    target: { kind: "past", task: "c" },
    title: null,
  });
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.start").id,
      error: { code: "agents.past_unavailable", detail: { reason: "folderGone" } },
    }),
  );
  expect(
    await screen.findByText("작업 폴더를 열 수 없거나 경로가 다른 곳을 가리킵니다. 위치를 다시 확인하세요."),
  ).toBeVisible();
});

test("an open continuation forgets a deleted source but keeps my writing", async () => {
  const wire = new ProjectWire();
  wire.capabilities = chatReady({ models: null });
  const id = "forgotten-id";
  useAgentsUi.getState().setCreating(true, {
    kind: "directory",
    profile: "codex",
    past: { task: id },
    prompt: "",
    chosen: { codex: { model: "source-model" } },
  });
  render(
    <RpcProvider client={wire.client}>
      <NewTaskDialog open onCreated={vi.fn()} onOpenChange={vi.fn()} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.get")).toHaveLength(1));
  await act(async () => {
    wire.reply("agents.get", {
      ...chatTask(id, "closed"),
      profile: "codex",
      imported: true,
      title: "지운 제목",
      workdir: "/forgotten",
    });
    wire.reply("agents.conversation", conversation(id, { tool: "codex" }));
    wire.reply("agents.profiles", { items: profiles });
  });
  await screen.findByText("지운 제목");
  expect(screen.getByText("지운 제목")).toBeVisible();
  fireEvent.change(screen.getByLabelText("지시문"), { target: { value: "내 지시" } });
  fireEvent.change(screen.getByLabelText("제목"), { target: { value: "내 제목" } });
  expect(localStorage.getItem("devbox.startDraft")).not.toMatch(/지운 제목|\/forgotten/);
  fireEvent.click(button("시작"));
  await screen.findByText("다른 곳에서 이 대화를 닫았습니까?");
  act(() => forget([id]));
  await waitFor(() => expect(screen.queryByText("지운 제목")).toBeNull());
  expect(screen.getByLabelText("지시문")).toHaveValue("내 지시");
  expect(screen.getByLabelText("제목")).toHaveValue("내 제목");
  expect(localStorage.getItem("devbox.startDraft")).not.toMatch(/source-model|past|forgotten|지운 제목/);
  fireEvent.click(button("시작"));
  expect(wire.requests("agents.start")).toHaveLength(0);
  expect(screen.queryByText("다른 곳에서 이 대화를 닫았습니까?")).toBeNull();
  expect(button("비우기")).toBeEnabled();
  fireEvent.click(screen.getByLabelText("독립 폴더"));
  await waitFor(() => expect(button("시작")).toBeEnabled());
  fireEvent.click(button("시작"));
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  expect(wire.request("agents.start").params).toMatchObject({
    target: { kind: "managed" },
    prompt: "내 지시",
    title: "내 제목",
  });
});

test("an_imported_talk_asks_once", async () => {
  const { wire, closed } = await open({}, { imported: true }, true);
  const input = screen.getByLabelText("지시문");
  fireEvent.compositionStart(input);
  fireEvent.keyDown(input, { key: "Enter", ctrlKey: true, isComposing: true });
  fireEvent.keyDown(input, { key: "Escape", isComposing: true });
  expect(closed).not.toHaveBeenCalled();
  expect(screen.queryByText("다른 곳에서 이 대화를 닫았습니까?")).toBeNull();
  fireEvent.compositionEnd(input);
  fireEvent.click(button("시작"));
  await screen.findByText("다른 곳에서 이 대화를 닫았습니까?");
  fireEvent.click(button("취소"));
  expect(wire.requests("agents.start")).toHaveLength(0);
  fireEvent.click(button("시작"));
  fireEvent.click(await screen.findByRole("button", { name: "닫았습니다. 이어서 하기" }));
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  expect(wire.request("agents.start").params).toMatchObject({ target: { kind: "past", task: "c", alone: true } });
});

test("detachment cannot adopt another window's newer revision", async () => {
  await open();
  fireEvent.change(screen.getByLabelText("지시문"), { target: { value: "내 글" } });
  const newer = {
    ...useStartDraft.getState().draft!,
    past: undefined,
    requestId: "newer",
    prompt: "새 글",
    handover: { from: "other" },
  };
  const raw = JSON.stringify({ state: { draft: newer }, version: 0 });
  localStorage.setItem("devbox.startDraft", raw);
  act(() => forget(["c"]));
  expect(await screen.findByText("쓰던 초안을 바꿀까요?")).toBeVisible();
  fireEvent.click(button("초안 열기"));
  expect(screen.getByLabelText("지시문")).toHaveValue("새 글");
  expect(localStorage.getItem("devbox.startDraft")).toBe(raw);
});
