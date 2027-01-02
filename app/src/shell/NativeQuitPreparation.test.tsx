import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { ApiWorkspace } from "../features/tools/api/ApiWorkspace";
import { ApiBackendProvider } from "../features/tools/api/backend";
import { EnvEditor, resetEnvDrafts } from "../features/tools/api/EnvEditor";
import { useEnvDrafts } from "../features/tools/api/envDraftStore";
import { emptyDraft } from "../features/tools/api/model/draft";
import { fileFromDraft } from "../features/tools/api/model/fileDraft";
import { ApiQuitDialog, useQuitGuard } from "../features/tools/api/quitGuard";
import { useApiTabs } from "../features/tools/api/store";
import { FakeBackend } from "../features/tools/api/test-backend";
import { editRequest } from "../features/tools/api/test-draft";
import { AutomationDialog } from "../features/workflows/AutomationDialog";
import { currentId, WorkflowWire } from "../features/workflows/fixtures";
import { WorkflowDialog } from "../features/workflows/WorkflowDialog";
import { WorkspaceWire } from "../features/workspaces/fixtures";
import { WorkspaceDialog } from "../features/workspaces/WorkspaceDialog";
import { RpcProvider } from "../rpc/RpcProvider";
import { NativeQuitPreparation } from "./NativeQuitPreparation";

const mocks = vi.hoisted(() => ({
  label: "main",
  invoke: vi.fn(),
  listen: vi.fn(),
  prepare: vi.fn(),
  cancel: vi.fn(),
  abort: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: mocks.label }) }));
vi.mock("../features/documents/store", () => ({
  useDocuments: {
    subscribe: () => () => {},
    getState: () => ({
      prepareWindowClose: mocks.prepare,
      cancelWindowClose: mocks.cancel,
      abortWindowClose: mocks.abort,
    }),
  },
}));
const listeners = new Map<string, (event: { payload: number }) => void>();
beforeEach(() => {
  vi.clearAllMocks();
  listeners.clear();
  mocks.label = "main";
  mocks.invoke.mockImplementation(async (command) => (command === "quit_window_ready" ? 42 : undefined));
  mocks.listen.mockImplementation(async (name, cb) => {
    listeners.set(name, cb);
    return () => listeners.delete(name);
  });
  mocks.prepare.mockResolvedValue(true);
});
afterEach(() => {
  cleanup();
  useQuitGuard.getState().request?.answer(false);
  useApiTabs.getState().reset();
  resetEnvDrafts();
});

test.each(["main", "popout-note-owned", "popout-code-owned"])(
  "%s listens before registering and ACKs only after persistence",
  async (label) => {
    mocks.label = label;
    let finish!: (value: boolean) => void;
    mocks.prepare.mockImplementation(
      () =>
        new Promise<boolean>((resolve) => {
          finish = resolve;
        }),
    );
    render(<NativeQuitPreparation />);
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("quit_window_ready"));
    expect(listeners.size).toBe(2);
    act(() => listeners.get("devbox://prepare-quit")?.({ payload: 7 }));
    expect(mocks.prepare).toHaveBeenCalledTimes(1);
    expect(mocks.invoke).not.toHaveBeenCalledWith("quit_prepared", expect.anything());
    await act(async () => finish(true));
    expect(mocks.invoke).toHaveBeenCalledWith("quit_prepared", { round: 7, lease: 42, safe: true });
    act(() => listeners.get("devbox://cancel-quit")?.({ payload: 6 }));
    expect(mocks.cancel).not.toHaveBeenCalled();
    act(() => listeners.get("devbox://cancel-quit")?.({ payload: 7 }));
    expect(mocks.cancel).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("alert")).toHaveTextContent("종료를 취소");
  },
);

test("terminal popouts do not claim document readiness", async () => {
  mocks.label = "popout-terminal-owned";
  render(<NativeQuitPreparation />);
  await act(async () => {});
  expect(mocks.listen).not.toHaveBeenCalled();
  expect(mocks.invoke).not.toHaveBeenCalled();
});

test("main asks about unsaved API changes before documents, and [취소] is not reported as a failure", async () => {
  editRequest();
  render(
    <>
      <NativeQuitPreparation />
      <ApiQuitDialog />
    </>,
  );
  await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("quit_window_ready"));
  act(() => listeners.get("devbox://prepare-quit")?.({ payload: 7 }));
  expect(screen.getByRole("dialog", { name: "저장하지 않은 API 변경이 있습니다" })).toBeInTheDocument();
  expect(mocks.prepare).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "취소" }));
  await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("quit_prepared", { round: 7, lease: 42, safe: false }));
  act(() => listeners.get("devbox://cancel-quit")?.({ payload: 7 }));
  expect(mocks.prepare).not.toHaveBeenCalled();
  expect(screen.queryByRole("alert")).toBeNull();
});

test.each(["popout-note-owned", "popout-code-owned"])(
  "%s has no API tabs and goes straight to documents",
  async (label) => {
    mocks.label = label;
    editRequest();
    render(<NativeQuitPreparation />);
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("quit_window_ready"));
    act(() => listeners.get("devbox://prepare-quit")?.({ payload: 7 }));
    expect(mocks.prepare).toHaveBeenCalledTimes(1);
    expect(useQuitGuard.getState().request).toBeUndefined();
  },
);

const personal = { kind: "personal" } as const;
const prepare = (round: number) => act(async () => listeners.get("devbox://prepare-quit")?.({ payload: round }));
const cancel = (round: number) => act(async () => listeners.get("devbox://cancel-quit")?.({ payload: round }));
const acknowledgements = () =>
  mocks.invoke.mock.calls.filter(([command]) => command === "quit_prepared").map(([, args]) => args);
async function tools() {
  const backend = new FakeBackend();
  useApiTabs.getState().openNew(personal);
  render(
    <>
      <NativeQuitPreparation />
      <ApiQuitDialog />
      <ApiBackendProvider backend={backend}>
        <EnvEditor root={personal} />
        <ApiWorkspace />
      </ApiBackendProvider>
    </>,
  );
  await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("quit_window_ready"));
  fireEvent.click(screen.getByRole("button", { name: "새 환경" }));
  return { backend, url: screen.getByLabelText("URL"), env: screen.getByLabelText("환경 이름") };
}

test.each([false, true])(
  "freezes every API draft before document preparation and through rollback, dirty=%s",
  async (dirty) => {
    const { backend, url, env } = await tools();
    const value = dirty ? "https://prior.invalid/" : "";
    if (dirty) {
      fireEvent.change(url, { target: { value } });
      fireEvent.change(env, { target: { value: "prior" } });
    }
    const tabs = useApiTabs.getState().tabs;
    const drafts = useEnvDrafts.getState().byRoot;
    let finish!: (safe: boolean) => void;
    mocks.prepare.mockImplementationOnce(
      () =>
        new Promise<boolean>((resolve) => {
          finish = resolve;
        }),
    );
    await prepare(7);
    if (dirty) fireEvent.click(screen.getByRole("button", { name: "변경 버리고 종료" }));
    await waitFor(() => expect(mocks.prepare).toHaveBeenCalledOnce());
    expect(acknowledgements()).toEqual([]);
    expect(url.closest("[inert]")).not.toBeNull();
    expect(env.closest("[inert]")).not.toBeNull();
    await act(async () => finish(true));
    expect(acknowledgements()).toEqual([{ round: 7, lease: 42, safe: true }]);
    await cancel(6);
    // jsdom dispatches even on inert elements. The store must reject stale callbacks as well.
    fireEvent.change(url, { target: { value: "https://after.invalid/" } });
    fireEvent.change(env, { target: { value: "after" } });
    fireEvent.click(screen.getByRole("button", { name: "변수 추가" }));
    act(() => {
      const state = useApiTabs.getState();
      const tab = tabs[0]!;
      state.setDraft(tab.key, { ...emptyDraft(), url: "https://key.invalid/" });
      state.setDraftById(tab.id, { ...emptyDraft(), url: "https://id.invalid/" });
      state.update(tab.key, { name: "webhook", draft: emptyDraft() });
      state.updateById(tab.id, { draft: emptyDraft() });
      state.close(tab.key);
      state.openNew(personal);
    });
    expect(useApiTabs.getState().tabs).toBe(tabs);
    expect(useEnvDrafts.getState().byRoot).toBe(drafts);
    expect(backend.write).not.toHaveBeenCalled();
    expect(backend.send).not.toHaveBeenCalled();
    expect(acknowledgements()).toEqual([{ round: 7, lease: 42, safe: true }]);
    await cancel(7);
    expect(url.closest("[inert]")).toBeNull();
    expect(env.closest("[inert]")).toBeNull();
    expect(url).toHaveValue(value);
    fireEvent.change(url, { target: { value: "https://resumed.invalid/" } });
    fireEvent.change(env, { target: { value: "resumed" } });
    expect(useApiTabs.getState().tabs[0]?.draft.url).toBe("https://resumed.invalid/");
    expect(useEnvDrafts.getState().byRoot.personal?.editing?.name).toBe("resumed");
  },
);

test.each(["url", "env"] as const)(
  "a changed %s with the same dirty count cannot reuse a discard prompt",
  async (field) => {
    const input = (await tools())[field];
    fireEvent.change(input, { target: { value: "prior" } });
    await prepare(7);
    const discard = screen.getByRole("button", { name: "변경 버리고 종료" });
    fireEvent.change(input, { target: { value: "changed" } });
    fireEvent.click(discard);
    await act(async () => {});
    expect(acknowledgements()).toEqual([{ round: 7, lease: 42, safe: false }]);
    expect(mocks.prepare).not.toHaveBeenCalled();
    await cancel(7);
    expect(screen.getByRole("alert")).toHaveTextContent(/API.*다시 시도/);
    expect(input).toHaveValue("changed");
    await prepare(8);
    expect(useQuitGuard.getState().request).toBeDefined();
  },
);

test.each(["url", "env"] as const)(
  "an unfinished %s composition refuses native quit without losing its final input",
  async (field) => {
    const input = (await tools())[field];
    fireEvent.compositionStart(input);
    await prepare(7);
    expect(acknowledgements()).toEqual([{ round: 7, lease: 42, safe: false }]);
    expect(mocks.prepare).not.toHaveBeenCalled();
    await cancel(7);
    expect(screen.getByRole("alert")).toHaveTextContent(/API.*다시 시도/);
    fireEvent.compositionEnd(input);
    fireEvent.change(input, { target: { value: "조합" } });
    await prepare(8);
    expect(useQuitGuard.getState().request).toBeDefined();
    expect(input).toHaveValue("조합");
  },
);

test("a pending environment write prevents approval even if its current values have reverted", async () => {
  const { backend, env } = await tools();
  let release!: () => void;
  backend.write.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        release = () => resolve({ digest: "d1", rev: "1" });
      }),
  );
  fireEvent.change(env, { target: { value: "saving" } });
  fireEvent.click(screen.getByRole("button", { name: "환경 저장" }));
  expect(backend.write).toHaveBeenCalledOnce();
  fireEvent.change(env, { target: { value: "새 환경" } });
  await prepare(7);
  expect(acknowledgements()).toEqual([{ round: 7, lease: 42, safe: false }]);
  await cancel(7);
  expect(screen.getByRole("alert")).toHaveTextContent(/API.*다시 시도/);
  await act(async () => release());
  await prepare(8);
  expect(useQuitGuard.getState().request?.environments).toBe(1);
});

test("a request write cannot turn an unchanged URL into an unapproved edit after close", async () => {
  const { backend } = await tools();
  const path = "a.request.json";
  const saved = JSON.stringify(fileFromDraft(emptyDraft(), "A"));
  const digest = backend.seed(personal, path, saved);
  act(() => {
    useApiTabs.getState().openFile(personal, path, saved, digest);
  });
  const url = screen.getByLabelText("URL");
  let release!: () => void;
  backend.write.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        release = () => resolve({ digest: "d2", rev: "2" });
      }),
  );
  fireEvent.change(url, { target: { value: "https://saving.invalid/" } });
  fireEvent.click(screen.getByRole("button", { name: "저장" }));
  expect(backend.write).toHaveBeenCalledOnce();
  fireEvent.change(url, { target: { value: "" } });
  await prepare(7);
  expect(acknowledgements()).toEqual([{ round: 7, lease: 42, safe: false }]);
  await cancel(7);
  expect(screen.getByRole("alert")).toHaveTextContent(/API.*다시 시도/);
  await act(async () => release());
  await prepare(8);
  expect(useQuitGuard.getState().request?.requests).toBe(1);
});

test("a reply arriving after rollback cannot thaw the next API freeze", async () => {
  const { url } = await tools();
  let late!: () => void;
  mocks.invoke.mockImplementationOnce(
    () =>
      new Promise((_resolve, reject) => {
        late = () => reject(new Error("late refusal"));
      }),
  );
  await prepare(7);
  expect(url.closest("[inert]")).not.toBeNull();
  await cancel(7);
  expect(url.closest("[inert]")).toBeNull();
  await prepare(8);
  await act(async () => late());
  expect(acknowledgements()).toEqual([
    { round: 7, lease: 42, safe: true },
    { round: 8, lease: 42, safe: true },
  ]);
  expect(url.closest("[inert]")).not.toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
  await cancel(8);
  expect(url.closest("[inert]")).toBeNull();
});

test("a just-ended IME composition can still deliver an input event", async () => {
  const { url } = await tools();
  fireEvent.compositionStart(url);
  fireEvent.compositionEnd(url);
  await prepare(7);
  expect(acknowledgements()).toEqual([{ round: 7, lease: 42, safe: false }]);
  fireEvent.change(url, { target: { value: "조합" } });
  await cancel(7);
  expect(useApiTabs.getState().tabs[0]?.draft.url).toBe("조합");
});

test.each([false, true])("an edited Save As name refuses exit until the dialog is closed, saved=%s", async (saved) => {
  const { backend } = await tools();
  if (saved) {
    const path = "a.request.json";
    const text = JSON.stringify(fileFromDraft(emptyDraft(), "A"));
    act(() => {
      useApiTabs.getState().openFile(personal, path, text, backend.seed(personal, path, text));
    });
  }
  fireEvent.click(screen.getByRole("button", { name: "새 요청으로 저장" }));
  const name = screen.getByLabelText("요청 이름");
  fireEvent.change(name, { target: { value: "owned name" } });
  await prepare(7);
  expect(acknowledgements()).toEqual([{ round: 7, lease: 42, safe: false }]);
  expect(mocks.prepare).not.toHaveBeenCalled();
  expect(JSON.stringify(mocks.invoke.mock.calls)).not.toContain("owned name");
  await cancel(7);
  expect(name).toHaveValue("owned name");
  fireEvent.click(screen.getByRole("button", { name: "취소" }));
  await prepare(8);
  expect(acknowledgements().at(-1)).toEqual({ round: 8, lease: 42, safe: true });
  expect(backend.write).not.toHaveBeenCalled();
  expect(backend.send).not.toHaveBeenCalled();
  await cancel(8);
});

test("an untouched Save As dialog stays locked on native approval and remains usable after rollback", async () => {
  await tools();
  fireEvent.click(screen.getByRole("button", { name: "새 요청으로 저장" }));
  const name = screen.getByLabelText("요청 이름");
  const original = name.getAttribute("value");
  await prepare(7);
  expect(acknowledgements()).toEqual([{ round: 7, lease: 42, safe: true }]);
  expect(name).toBeDisabled();
  fireEvent.change(name, { target: { value: "late edit" } });
  await cancel(7);
  expect(name).toHaveValue(original);
  expect(name).toBeEnabled();
});

const discardInput = () => screen.getByRole("button", { name: "입력 버리고 종료" });
const change = (input: HTMLElement, value: string) => fireEvent.change(input, { target: { value } });

async function workflowEditor(automatic = false) {
  const wire = new WorkflowWire();
  render(
    <>
      <NativeQuitPreparation />
      <ApiQuitDialog />
      <RpcProvider client={wire.client}>
        {automatic ? (
          <AutomationDialog task="owned" onClose={vi.fn()} />
        ) : (
          <WorkflowDialog close={vi.fn()} definition={currentId} />
        )}
      </RpcProvider>
    </>,
  );
  await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("quit_window_ready"));
  const input = await screen.findByLabelText(automatic ? "보낼 고정 지시" : "워크플로 이름");
  return { wire, input };
}

test("main asks before discarding a workflow and refuses an edit made during that review", async () => {
  const { wire, input } = await workflowEditor();
  change(input, "보존할 입력");
  await prepare(7);
  expect(mocks.prepare).not.toHaveBeenCalled();
  expect(acknowledgements()).toEqual([]);
  const discard = discardInput();
  expect(screen.getByRole("button", { name: "취소" })).toHaveFocus();
  change(input, "바뀐 입력");
  fireEvent.click(discard);
  await act(async () => {});
  expect(acknowledgements()).toEqual([{ round: 7, lease: 42, safe: false }]);
  await cancel(7);
  expect(input).toHaveValue("바뀐 입력");
  expect(wire.requests("workflows.save")).toHaveLength(0);
  expect(JSON.stringify(mocks.invoke.mock.calls)).not.toContain("입력");
});

test("a scheduled time alone is an unsaved automation input on native quit", async () => {
  const { wire } = await workflowEditor(true);
  const time = screen.getByLabelText("이 시각부터");
  change(time, "2030-04-15T11:20");
  await prepare(7);
  expect(mocks.prepare).not.toHaveBeenCalled();
  expect(discardInput()).toBeEnabled();
  fireEvent.click(screen.getByRole("button", { name: "취소" }));
  await act(async () => {});
  expect(acknowledgements()).toEqual([{ round: 7, lease: 42, safe: false }]);
  await cancel(7);
  expect(time).toHaveValue("2030-04-15T11:20");
  expect(wire.requests("workflows.grant")).toHaveLength(0);
});

test.each([false, true])("workflow input stays frozen until its own rollback, edited=%s", async (edited) => {
  const { wire, input } = await workflowEditor();
  const name = edited ? "보존할 입력" : wire.definition.name;
  if (edited) change(input, name);
  const save = screen.getByRole("button", { name: "저장 내용 확인" });
  let finish!: (result: boolean) => void;
  mocks.prepare.mockImplementationOnce(
    () =>
      new Promise<boolean>((resolve) => {
        finish = resolve;
      }),
  );
  await prepare(7);
  if (edited) fireEvent.click(discardInput());
  await waitFor(() => expect(mocks.prepare).toHaveBeenCalledOnce());
  expect(acknowledgements()).toEqual([]);
  expect(input.closest("[inert]")).not.toBeNull();
  change(input, "늦게 도착한 입력");
  fireEvent.click(save);
  expect(screen.queryByRole("button", { name: "확인하고 저장" })).toBeNull();
  await act(async () => finish(true));
  expect(acknowledgements()).toEqual([{ round: 7, lease: 42, safe: true }]);
  await cancel(6);
  expect(input.closest("[inert]")).not.toBeNull();
  change(input, "이전 요청");
  await cancel(7);
  expect(input.closest("[inert]")).toBeNull();
  expect(input).toHaveValue(name);
  change(input, "계속 편집");
  expect(input).toHaveValue("계속 편집");
  expect(wire.requests("workflows.save")).toHaveLength(0);
});

test("cancelling in API or document review keeps a fixed instruction available for the next attempt", async () => {
  editRequest();
  const { wire, input } = await workflowEditor(true);
  change(input, "전송하지 않을 지시");
  for (const round of [7, 8]) {
    await prepare(round);
    fireEvent.click(discardInput());
    const next = await screen.findByRole("button", { name: "변경 버리고 종료" });
    expect(input.closest("[inert]")).not.toBeNull();
    if (round === 7) fireEvent.click(screen.getByRole("button", { name: "취소" }));
    else {
      mocks.prepare.mockResolvedValueOnce(false);
      fireEvent.click(next);
    }
    await waitFor(() => expect(acknowledgements().at(-1)).toEqual({ round, lease: 42, safe: false }));
    await cancel(round);
    expect(input.closest("[inert]")).toBeNull();
    expect(input).toHaveValue("전송하지 않을 지시");
  }
  expect(mocks.prepare).toHaveBeenCalledOnce();
  expect(wire.requests("workflows.grant")).toHaveLength(0);
  expect(JSON.stringify(mocks.invoke.mock.calls)).not.toContain("지시");
});

test("native preparation does not steal a composing input or its delayed final change", async () => {
  const { input } = await workflowEditor(true);
  fireEvent.compositionStart(input);
  await prepare(7);
  expect(acknowledgements()).toEqual([{ round: 7, lease: 42, safe: false }]);
  await cancel(7);
  fireEvent.compositionEnd(input);
  await prepare(8);
  expect(acknowledgements().at(-1)).toEqual({ round: 8, lease: 42, safe: false });
  change(input, "한글");
  await cancel(8);
  await prepare(9);
  expect(discardInput()).toBeEnabled();
  await cancel(9);
  expect(input).toHaveValue("한글");
  expect(mocks.prepare).not.toHaveBeenCalled();
});

test("native quit cannot accept a pending workflow save", async () => {
  const { wire, input } = await workflowEditor();
  wire.hold.add("workflows.save");
  change(input, "저장 중");
  const review = screen.getByRole("button", { name: "저장 내용 확인" });
  await waitFor(() => expect(review).toBeEnabled());
  fireEvent.click(review);
  fireEvent.click(screen.getByRole("button", { name: "확인하고 저장" }));
  await waitFor(() => expect(wire.requests("workflows.save")).toHaveLength(1));
  await prepare(7);
  expect(acknowledgements()).toEqual([{ round: 7, lease: 42, safe: false }]);
  expect(mocks.prepare).not.toHaveBeenCalled();
  await cancel(7);
  await act(async () => wire.close());
  expect(input).toHaveValue("저장 중");
  expect(wire.requests("workflows.save")).toHaveLength(1);
});

test("a manually selected workflow step requires discard even without a typed instruction", async () => {
  const wire = new WorkflowWire();
  wire.run.definition.steps[0]!.action = { type: "check", projectId: "a", definition: "check", agentStep: null };
  render(
    <>
      <NativeQuitPreparation />
      <RpcProvider client={wire.client}>
        <AutomationDialog run={wire.run} onClose={vi.fn()} />
      </RpcProvider>
    </>,
  );
  await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("quit_window_ready"));
  const step = await screen.findByRole("checkbox", { name: "1. 검토 자동 실행" });
  fireEvent.click(step);
  await prepare(7);
  expect(discardInput()).toBeEnabled();
  await cancel(7);
  expect(step).toBeChecked();
  expect(mocks.prepare).not.toHaveBeenCalled();
  expect(wire.requests("workflows.grant")).toHaveLength(0);
});

test("workspace edits are reviewed and kept when a later native round is cancelled", async () => {
  const wire = new WorkspaceWire();
  render(
    <>
      <NativeQuitPreparation />
      <RpcProvider client={wire.client}>
        <WorkspaceDialog close={vi.fn()} />
      </RpcProvider>
    </>,
  );
  await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("quit_window_ready"));
  fireEvent.click(screen.getByRole("button", { name: "새 공간" }));
  const input = await screen.findByLabelText("공간 이름");
  change(input, "편집하는 공간");
  await prepare(7);
  fireEvent.click(discardInput());
  await waitFor(() => expect(acknowledgements()).toEqual([{ round: 7, lease: 42, safe: true }]));
  change(input, "잠긴 동안 무시");
  await cancel(7);
  expect(input).toHaveValue("편집하는 공간");
  expect(wire.requests("workspaces.save")).toHaveLength(0);
});
