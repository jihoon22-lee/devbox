import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { NativeMainController } from "./NativeMainController";
import { useNativeRuntime } from "./nativeRuntime";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn(), label: "main" }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: mocks.label }) }));
const emptyCapture = { lease: 42, revision: 0, hasDraft: false };
const unsaved = { lease: 42, revision: 1, hasDraft: true };
let listeners: Map<string, (event: { payload: unknown }) => void>;
beforeEach(() => {
  Object.assign(window, { __TAURI_INTERNALS__: {} });
  mocks.label = "main";
  mocks.invoke
    .mockReset()
    .mockImplementation(async (name) =>
      name === "app_preferences"
        ? { autostartAsked: false, autostart: false, trayNoticeShown: false }
        : name === "capture_has_draft"
          ? emptyCapture
          : undefined,
    );
  listeners = new Map();
  mocks.listen.mockReset().mockImplementation(async (name, callback) => {
    listeners.set(name, callback);
    return () => listeners.delete(name);
  });
  useNativeRuntime.setState({ openTasks: null, intents: [], readAutomation: null });
});
afterEach(() => {
  cleanup();
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
});
test("quit remains safe before the connection gate is ready and unknown tasks require cancellation-first confirmation", async () => {
  render(<NativeMainController ready={false} />);
  await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("app_intents_ready"));
  expect(mocks.invoke).not.toHaveBeenCalledWith("app_preferences");
  act(() => listeners.get("devbox://quit")?.({ payload: null }));
  expect(await screen.findByRole("dialog", { name: "devbox 종료" })).toHaveTextContent("확인하지 못했습니다");
  expect(screen.getByRole("button", { name: "취소" })).toHaveFocus();
  expect(screen.queryByRole("button", { name: "캡처 열기" })).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "취소" }));
  expect(called("quit_app")).toHaveLength(0);
});
test("first run appears only ready on main, records choice and does not reopen on reconnection", async () => {
  const view = render(<NativeMainController ready={false} />);
  view.rerender(<NativeMainController ready />);
  expect(await screen.findByRole("checkbox")).toBeChecked();
  await userEvent.click(screen.getByRole("button", { name: "시작하기" }));
  await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("set_autostart", { enabled: true, firstRun: true }));
  view.rerender(<NativeMainController ready={false} />);
  view.rerender(<NativeMainController ready />);
  expect(screen.queryByRole("checkbox")).not.toBeInTheDocument();
  expect(mocks.invoke.mock.calls.filter(([name]) => name === "app_preferences")).toHaveLength(1);
});
test("known open task count survives disconnection and full exit uses native exit command", async () => {
  useNativeRuntime.setState({ openTasks: 3 });
  render(<NativeMainController ready={false} />);
  await waitFor(() => expect(listeners.has("devbox://quit")).toBe(true));
  act(() => listeners.get("devbox://quit")?.({ payload: null }));
  expect(await screen.findByRole("dialog")).toHaveTextContent("에이전트 3개");
  expect(screen.getByRole("dialog")).toHaveTextContent("WSL과 함께 종료될 수 있습니다");
  expect(screen.queryByRole("button", { name: "캡처 열기" })).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "종료" }));
  expect(mocks.invoke).toHaveBeenCalledWith("quit_app", { capture: emptyCapture });
});
test("popouts never register global intents or read first run settings", async () => {
  mocks.label = "popout-terminal-owned";
  render(<NativeMainController ready />);
  await act(async () => {});
  expect(mocks.invoke).not.toHaveBeenCalled();
  expect(mocks.listen).not.toHaveBeenCalled();
});
test("zero task count from a disconnected snapshot still requires a warning", async () => {
  useNativeRuntime.setState({ openTasks: 0, snapshotCurrent: false });
  render(<NativeMainController ready={false} />);
  await waitFor(() => expect(listeners.has("devbox://quit")).toBe(true));
  act(() => listeners.get("devbox://quit")?.({ payload: null }));
  expect(await screen.findByRole("dialog")).toHaveTextContent("확인하지 못했습니다");
  expect(called("quit_app")).toHaveLength(0);
});
test("a current confirmed empty snapshot still confirms, and pending quit requests do not duplicate exit", async () => {
  useNativeRuntime.setState({ openTasks: 0, snapshotCurrent: true });
  let finish!: () => void;
  mocks.invoke.mockImplementation((name) =>
    name === "quit_app"
      ? new Promise<void>((resolve) => {
          finish = resolve;
        })
      : Promise.resolve(name === "capture_has_draft" ? emptyCapture : undefined),
  );
  render(<NativeMainController ready={false} />);
  await waitFor(() => expect(listeners.has("devbox://quit")).toBe(true));
  act(() => {
    listeners.get("devbox://quit")?.({ payload: null });
    listeners.get("devbox://quit")?.({ payload: null });
  });
  const exits = () => mocks.invoke.mock.calls.filter(([name]) => name === "quit_app");
  await screen.findByRole("dialog", { name: "devbox 종료" });
  expect(exits()).toHaveLength(0);
  await userEvent.click(screen.getByRole("button", { name: "종료" }));
  await waitFor(() => expect(exits()).toHaveLength(1));
  await act(async () => {});
  expect(exits()).toHaveLength(1);
  await act(async () => finish());
});
test("native palette events carry only a numeric trace ID into the intent queue", async () => {
  render(<NativeMainController ready={false} />);
  await waitFor(() => expect(listeners.has("devbox://palette")).toBe(true));
  act(() => listeners.get("devbox://palette")?.({ payload: { traceId: 5 } }));
  act(() => listeners.get("devbox://palette")?.({ payload: { traceId: null } }));
  act(() => listeners.get("devbox://palette")?.({ payload: null }));
  expect(useNativeRuntime.getState().intents).toEqual([
    { kind: "palette", traceId: 5 },
    { kind: "palette" },
    { kind: "palette" },
  ]);
});

type Saved = { autostartAsked: boolean; autostart: boolean; trayNoticeShown: boolean };
/** A native store that keeps what the first-run commands saved, as settings.json does across app restarts. */
function nativeStore(initial: Partial<Saved> = {}, failAsked = false) {
  const saved: Saved = { autostartAsked: false, autostart: false, trayNoticeShown: false, ...initial };
  mocks.invoke.mockReset().mockImplementation(async (name, args) => {
    if (name === "app_preferences") return { ...saved };
    if (name === "set_autostart") {
      saved.autostart = args.enabled;
      saved.autostartAsked ||= args.firstRun;
      return { ...saved };
    }
    if (name === "mark_autostart_asked") {
      if (failAsked) throw new Error("owned fixture failure");
      saved.autostartAsked = true;
      return undefined;
    }
    return undefined;
  });
  return saved;
}
const called = (command: string) => mocks.invoke.mock.calls.filter(([name]) => name === command);
const reads = () => called("app_preferences").length;
const firstRun = () => screen.queryByRole("dialog", { name: "devbox 시작하기" });
const overlay = () => document.querySelector("[data-dialog-overlay]") as HTMLElement;

test("later_is_remembered_across_restarts", async () => {
  const saved = nativeStore();
  const first = render(<NativeMainController ready />);
  await userEvent.click(await screen.findByRole("button", { name: "나중에" }));
  expect(firstRun()).not.toBeInTheDocument();
  await waitFor(() => expect(saved.autostartAsked).toBe(true));
  // Asking later saves that the question was asked and nothing else: autostart is neither read nor set.
  expect(saved.autostart).toBe(false);
  expect(called("mark_autostart_asked")).toEqual([["mark_autostart_asked"]]);
  expect(called("set_autostart")).toEqual([]);
  expect(reads()).toBe(1);
  first.unmount();
  // The app starts again and reads the same native settings: nothing is asked.
  render(<NativeMainController ready />);
  await waitFor(() => expect(reads()).toBe(2));
  await act(async () => {});
  expect(firstRun()).not.toBeInTheDocument();
});

test.each([
  ["Escape", () => userEvent.keyboard("{Escape}")],
  ["a click on the overlay", () => userEvent.click(overlay())],
])("%s closes the first-run dialog as 나중에 does", async (_, dismiss) => {
  const saved = nativeStore();
  render(<NativeMainController ready />);
  await screen.findByRole("dialog", { name: "devbox 시작하기" });
  await dismiss();
  await waitFor(() => expect(saved.autostartAsked).toBe(true));
  expect(firstRun()).not.toBeInTheDocument();
  expect(saved.autostart).toBe(false);
  expect(called("mark_autostart_asked")).toHaveLength(1);
  expect(called("set_autostart")).toEqual([]);
});

test("나중에 leaves an autostart that is already on exactly as it is", async () => {
  const saved = nativeStore({ autostart: true });
  render(<NativeMainController ready />);
  await userEvent.click(await screen.findByRole("button", { name: "나중에" }));
  await waitFor(() => expect(saved.autostartAsked).toBe(true));
  expect(saved.autostart).toBe(true);
  expect(called("set_autostart")).toEqual([]);
});

test("a failed save of 나중에 closes the dialog, says so, and 다시 시도 asks again", async () => {
  const saved = nativeStore({}, true);
  render(<NativeMainController ready />);
  await userEvent.click(await screen.findByRole("button", { name: "나중에" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("첫 실행 선택을 저장하지 못했습니다");
  expect(firstRun()).not.toBeInTheDocument();
  expect(saved.autostartAsked).toBe(false);
  await userEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  expect(await screen.findByRole("dialog", { name: "devbox 시작하기" })).toBeInTheDocument();
});

test("시작하기 still saves the explicit choice and the question together", async () => {
  const saved = nativeStore();
  render(<NativeMainController ready />);
  await userEvent.click(await screen.findByRole("checkbox"));
  await userEvent.click(screen.getByRole("button", { name: "시작하기" }));
  await waitFor(() => expect(saved.autostartAsked).toBe(true));
  expect(called("set_autostart")).toEqual([["set_autostart", { enabled: false, firstRun: true }]]);
  expect(called("mark_autostart_asked")).toEqual([]);
});

/** From now on native says whether quick capture holds a draft; every other command succeeds. */
function captureDraft(present: boolean | Error) {
  mocks.invoke.mockImplementation(async (name) => {
    if (name !== "capture_has_draft") return undefined;
    if (present instanceof Error) throw present;
    return present ? unsaved : emptyCapture;
  });
}
async function requestQuit() {
  render(<NativeMainController ready={false} />);
  await waitFor(() => expect(listeners.has("devbox://quit")).toBe(true));
  act(() => listeners.get("devbox://quit")?.({ payload: null }));
}

test("열린 작업이 0개여도 종료를 확인한다", async () => {
  useNativeRuntime.setState({ openTasks: 0, snapshotCurrent: true });
  captureDraft(false);
  await requestQuit();
  const dialog = await screen.findByRole("dialog", { name: "devbox 종료" });
  expect(dialog).toHaveTextContent("앱을 끄면 에이전트 작업·서비스·터미널이 WSL과 함께 종료될 수 있습니다.");
  expect(dialog).not.toHaveTextContent("에이전트 0개");
  expect(dialog).not.toHaveTextContent("약 15초");
  expect(screen.getByRole("button", { name: "취소" })).toHaveFocus();
  expect(called("quit_app")).toEqual([]);
  await userEvent.click(screen.getByRole("button", { name: "종료" }));
  expect(called("quit_app")).toEqual([["quit_app", { capture: emptyCapture }]]);
});

test("개수를 모르면 '확인하지 못했습니다' 창이 뜬다", async () => {
  useNativeRuntime.setState({ openTasks: null, snapshotCurrent: false });
  captureDraft(false);
  await requestQuit();
  expect(await screen.findByRole("dialog", { name: "devbox 종료" })).toHaveTextContent(
    "실행 중인 작업을 확인하지 못했습니다. 앱을 끄면 에이전트 작업·서비스·터미널이 WSL과 함께 종료될 수 있습니다.",
  );
});

test("a new automatic delivery during quit needs another confirmation and never loses the capture", async () => {
  const readAutomation = vi
    .fn()
    .mockResolvedValueOnce({ active: 1, executing: 0, uncertain: 0, rev: "1" })
    .mockResolvedValue({ active: 0, executing: 1, uncertain: 1, rev: "2" });
  useNativeRuntime.setState({ openTasks: 0, snapshotCurrent: true, readAutomation });
  captureDraft(true);
  await requestQuit();
  const dialog = await screen.findByRole("dialog", { name: "devbox 종료" });
  expect(dialog).toHaveTextContent("자동 실행 허용 중 1건");
  await userEvent.click(screen.getByRole("button", { name: "버리고 종료" }));
  expect(called("quit_app")).toEqual([]);
  expect(dialog).toHaveTextContent("실행 중 1건 · 결과 확인 필요 1건");
  expect(dialog).toHaveTextContent("자동 실행 상태가 바뀌었습니다.");
  await userEvent.click(screen.getByRole("button", { name: "버리고 종료" }));
  expect(called("quit_app")).toEqual([["quit_app", { capture: unsaved }]]);
});

test("an unavailable follow-up query is never reported as no automatic work", async () => {
  useNativeRuntime.setState({
    openTasks: 0,
    snapshotCurrent: true,
    readAutomation: vi.fn().mockRejectedValue(new Error("private error")),
  });
  captureDraft(false);
  await requestQuit();
  const dialog = await screen.findByRole("dialog", { name: "devbox 종료" });
  expect(dialog).toHaveTextContent("자동 실행 상태를 확인하지 못했습니다.");
  expect(dialog).not.toHaveTextContent("private error");
  await userEvent.click(screen.getByRole("button", { name: "취소" }));
  expect(called("quit_app")).toEqual([]);
});

test("캡처 초안이 있으면 종료를 묻고 quit_app을 부르지 않는다", async () => {
  useNativeRuntime.setState({ openTasks: 0, snapshotCurrent: true });
  captureDraft(true);
  await requestQuit();
  const dialog = await screen.findByRole("dialog", { name: "devbox 종료" });
  expect(dialog).toHaveTextContent("빠른 캡처에 저장하지 않은 초안이 있습니다. 종료하면 사라집니다.");
  expect(dialog).toHaveTextContent("에이전트 작업·서비스·터미널이 WSL과 함께 종료될 수 있습니다. 빠른 캡처에");
  expect(dialog).not.toHaveTextContent("에이전트 0개");
  expect(screen.getByRole("button", { name: "취소" })).toHaveFocus();
  expect(screen.queryByRole("button", { name: "종료" })).toBeNull();
  expect(called("quit_app")).toEqual([]);
  await userEvent.click(screen.getByRole("button", { name: "캡처 열기" }));
  expect(called("capture_open")).toEqual([["capture_open"]]);
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  expect(called("quit_app")).toEqual([]);
});

test("running tasks and a draft are both named, and 버리고 종료 quits", async () => {
  useNativeRuntime.setState({ openTasks: 2, snapshotCurrent: true });
  captureDraft(true);
  await requestQuit();
  expect(await screen.findByRole("dialog", { name: "devbox 종료" })).toHaveTextContent(
    "에이전트 2개가 실행 중입니다. 앱을 끄면 에이전트 작업·서비스·터미널이 WSL과 함께 종료될 수 있습니다. 빠른 캡처에 저장하지 않은 초안이 있습니다. 종료하면 사라집니다.",
  );
  await userEvent.click(screen.getByRole("button", { name: "버리고 종료" }));
  await waitFor(() => expect(called("quit_app")).toEqual([["quit_app", { capture: unsaved }]]));
  expect(called("capture_open")).toEqual([]);
});

test("a failed draft check blocks exit and retry asks about the actual draft", async () => {
  useNativeRuntime.setState({ openTasks: 0, snapshotCurrent: true });
  captureDraft(new Error("owned fixture failure"));
  await requestQuit();
  const dialog = await screen.findByRole("dialog", { name: "devbox 종료" });
  expect(dialog).toHaveTextContent("빠른 캡처 초안을 확인하지 못했습니다");
  expect(screen.queryByRole("button", { name: "종료" })).toBeNull();
  captureDraft(true);
  await userEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  expect(await screen.findByRole("button", { name: "버리고 종료" })).toBeEnabled();
  expect(called("quit_app")).toEqual([]);
});

test("an untouched empty capture preloaded during confirmation supplies its current lease to quit", async () => {
  let draft = { ...emptyCapture, lease: 0 };
  mocks.invoke.mockImplementation(async (name) => (name === "capture_has_draft" ? draft : undefined));
  await requestQuit();
  const confirm = await screen.findByRole("button", { name: "종료" });
  draft = emptyCapture;
  await userEvent.click(confirm);
  expect(called("quit_app")).toEqual([["quit_app", { capture: emptyCapture }]]);
  expect(screen.queryByText(/빠른 캡처 내용이 바뀌었습니다/)).toBeNull();
});

test.each([
  [0, { ...emptyCapture, hasDraft: true }],
  [0, { ...emptyCapture, revision: 2 }],
  [41, emptyCapture],
  [42, { ...emptyCapture, lease: 0 }],
] as const)("a changed capture after lease %i still needs a decision for %o", async (lease, next) => {
  let draft = { ...emptyCapture, lease: Number(lease) };
  mocks.invoke.mockImplementation(async (name) => (name === "capture_has_draft" ? draft : undefined));
  await requestQuit();
  const confirm = await screen.findByRole("button", { name: "종료" });
  draft = next;
  await userEvent.click(confirm);
  expect(called("quit_app")).toEqual([]);
  expect(screen.getByRole("dialog")).toHaveTextContent("빠른 캡처 내용이 바뀌었습니다");
  expect(screen.getByRole("button", { name: "취소" })).toHaveFocus();
});

test("a new edit to a non-empty draft requires a new discard decision", async () => {
  let revision = 1;
  mocks.invoke.mockImplementation(async (name) =>
    name === "capture_has_draft" ? { lease: 42, revision, hasDraft: true } : undefined,
  );
  await requestQuit();
  const confirm = await screen.findByRole("button", { name: "버리고 종료" });
  revision++;
  await userEvent.click(confirm);
  expect(screen.getByRole("dialog")).toHaveTextContent("빠른 캡처 내용이 바뀌었습니다");
  expect(screen.getByRole("button", { name: "취소" })).toHaveFocus();
  expect(called("quit_app")).toEqual([]);
  await userEvent.click(confirm);
  expect(called("quit_app")).toEqual([["quit_app", { capture: { lease: 42, revision: 2, hasDraft: true } }]]);
});

test("a draft typed while the dialog is open turns 종료 into the draft question instead of quitting", async () => {
  useNativeRuntime.setState({ openTasks: 2, snapshotCurrent: true });
  captureDraft(false);
  await requestQuit();
  const dialog = await screen.findByRole("dialog", { name: "devbox 종료" });
  expect(dialog).not.toHaveTextContent("빠른 캡처");
  expect(screen.queryByRole("button", { name: "캡처 열기" })).toBeNull();
  // Quick capture stays available while the dialog asks; a draft is written there meanwhile.
  captureDraft(true);
  await userEvent.click(screen.getByRole("button", { name: "종료" }));
  expect(await screen.findByRole("button", { name: "버리고 종료" })).toBeEnabled();
  expect(dialog).toHaveTextContent("에이전트 2개가 실행 중입니다.");
  expect(dialog).toHaveTextContent("빠른 캡처에 저장하지 않은 초안이 있습니다. 종료하면 사라집니다.");
  expect(screen.getByRole("button", { name: "캡처 열기" })).toBeEnabled();
  expect(screen.getByRole("button", { name: "취소" })).toHaveFocus();
  expect(called("quit_app")).toEqual([]);
  await userEvent.click(screen.getByRole("button", { name: "버리고 종료" }));
  await waitFor(() => expect(called("quit_app")).toEqual([["quit_app", { capture: unsaved }]]));
  // [버리고 종료] also verifies the exact draft shown in the dialog.
  expect(called("capture_has_draft")).toHaveLength(3);
});

test("pressing 종료 twice while the draft is asked again starts one quit", async () => {
  useNativeRuntime.setState({ openTasks: 2, snapshotCurrent: true });
  captureDraft(false);
  await requestQuit();
  const confirm = await screen.findByRole("button", { name: "종료" });
  // Two presses that are not one double click (detail 0, as Enter or Space give): the pending
  // guard, not the double-click filter, keeps this to one quit.
  act(() => {
    fireEvent.click(confirm, { detail: 0 });
    fireEvent.click(confirm, { detail: 0 });
  });
  await waitFor(() => expect(called("quit_app")).toHaveLength(1));
  await act(async () => {});
  expect(called("quit_app")).toHaveLength(1);
  expect(called("capture_has_draft")).toHaveLength(2);
});

test("the second click of a double click on 종료 does not drop the draft the first click found", async () => {
  useNativeRuntime.setState({ openTasks: 2, snapshotCurrent: true });
  captureDraft(false);
  await requestQuit();
  await screen.findByRole("dialog", { name: "devbox 종료" });
  captureDraft(true);
  fireEvent.click(screen.getByRole("button", { name: "종료" }), { detail: 1 });
  const discard = await screen.findByRole("button", { name: "버리고 종료" });
  expect(called("quit_app")).toEqual([]);
  // The double click's second click lands where [종료] was, after the draft question replaced it.
  fireEvent.click(discard, { detail: 2 });
  expect(called("quit_app")).toEqual([]);
  expect(screen.getByRole("dialog", { name: "devbox 종료" })).toHaveTextContent("빠른 캡처에 저장하지 않은 초안이");
  fireEvent.click(discard, { detail: 1 });
  await waitFor(() => expect(called("quit_app")).toEqual([["quit_app", { capture: unsaved }]]));
  await act(async () => {});
});

test.each([
  ["Enter", "{Enter}"],
  ["Space", " "],
])("%s on 종료 still quits: a key press is not a double click", async (_, key) => {
  useNativeRuntime.setState({ openTasks: 3, snapshotCurrent: true });
  captureDraft(false);
  await requestQuit();
  (await screen.findByRole("button", { name: "종료" })).focus();
  await userEvent.keyboard(key);
  await waitFor(() => expect(called("quit_app")).toEqual([["quit_app", { capture: emptyCapture }]]));
});

test("cancelling a pending recheck prevents a late reply from quitting or changing the next dialog", async () => {
  captureDraft(true);
  await requestQuit();
  const confirm = await screen.findByRole("button", { name: "버리고 종료" });
  let resolve!: (value: typeof unsaved) => void;
  mocks.invoke.mockImplementationOnce(
    () =>
      new Promise((done) => {
        resolve = done;
      }),
  );
  fireEvent.click(confirm);
  fireEvent.click(screen.getByRole("button", { name: "취소" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  captureDraft(false);
  act(() => listeners.get("devbox://quit")?.({ payload: null }));
  expect(await screen.findByRole("button", { name: "종료" })).toBeEnabled();
  await act(async () => resolve(unsaved));
  expect(screen.getByRole("button", { name: "종료" })).toBeEnabled();
  expect(called("quit_app")).toHaveLength(0);
});

test.each([undefined, false, { ...unsaved, lease: -1 }, { ...unsaved, revision: 1.5 }])(
  "a malformed draft reply %j cannot authorize exit",
  async (value) => {
    mocks.invoke.mockImplementation(async (name) => (name === "capture_has_draft" ? value : undefined));
    await requestQuit();
    await userEvent.click(await screen.findByRole("button", { name: "다시 시도" }));
    expect(called("quit_app")).toHaveLength(0);
    expect(screen.getByRole("dialog")).toHaveTextContent("빠른 캡처 초안을 확인하지 못했습니다");
  },
);

test("a failed native prepare requires a new check and explicit decision", async () => {
  mocks.invoke.mockImplementation(async (name) => {
    if (name === "capture_has_draft") return unsaved;
    if (name === "quit_app") throw new Error("owned fixture");
  });
  await requestQuit();
  await userEvent.click(await screen.findByRole("button", { name: "버리고 종료" }));
  expect(screen.getByRole("dialog")).toHaveTextContent("종료를 취소했습니다. 작성 중인 입력과 빠른 캡처, 열린 문서");
  await userEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  expect(screen.getByRole("button", { name: "버리고 종료" })).toBeEnabled();
  expect(called("quit_app")).toHaveLength(1);
});

test("an unanswered initial capture query exposes retry and a late reply cannot replace its result", async () => {
  let complete!: (value: typeof emptyCapture) => void;
  mocks.invoke.mockImplementation(async (name) =>
    name === "capture_has_draft"
      ? new Promise((resolve) => {
          complete = resolve;
        })
      : undefined,
  );
  render(<NativeMainController ready={false} />);
  await waitFor(() => expect(listeners.has("devbox://quit")).toBe(true));
  vi.useFakeTimers();
  try {
    act(() => listeners.get("devbox://quit")?.({ payload: null }));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000);
    });
    expect(screen.getByRole("dialog")).toHaveTextContent("빠른 캡처 초안을 확인하지 못했습니다");
    captureDraft(true);
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "다시 시도" }));
    });
    await act(async () => complete(emptyCapture));
    expect(screen.getByRole("button", { name: "버리고 종료" })).toBeEnabled();
    expect(called("quit_app")).toHaveLength(0);
    fireEvent.click(screen.getByRole("button", { name: "취소" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  } finally {
    vi.useRealTimers();
  }
});
