import { act, fireEvent, renderHook } from "@testing-library/react";
import { useRequested } from "../features/agents/chat/requested";
import { agentCursor, useAgentsUi } from "../features/agents/ui";
import { useDocuments } from "../features/documents/store";
import { useNotifications } from "../features/notifications/store";
import { handleNewTerminals } from "../features/terminal/newTerminal";
import { registerTransformsNavigation, useTransformHandoff } from "../features/tools/transforms/handoff";
import { useToasts } from "../ui/Toast";
import { watchInput } from "../workbench/input";
import { activePane, closePane } from "../workbench/layout";
import { openTarget } from "../workbench/open";
import { resetWorkbench, useWorkbench } from "../workbench/store";
import { useCommands } from "./commands";
import { type MainNavigationPrompt, openMain, receiveMainNavigation } from "./openMain";

/** A secret being typed: what a move would really lose. */
function unkept(value = "typed") {
  const input = document.body.appendChild(document.createElement("input"));
  input.type = "password";
  input.setAttribute("data-unkept", "");
  input.value = value;
  return input;
}

afterEach(() => {
  useToasts.setState({ items: [] });
  useDocuments.setState({ windowClosing: false });
  vi.unstubAllGlobals();
});

test("the installed Tauri event API targets the main label on send and receive, and hides failed request data", async () => {
  const invoke = vi.fn(async (name: string) => {
    if (name === "plugin:event|emit_to") throw new Error("private selection");
    return 7;
  });
  vi.stubGlobal("__TAURI_INTERNALS__", { invoke, transformCallback: () => 1 });
  vi.stubGlobal("__TAURI_EVENT_PLUGIN_INTERNALS__", { unregisterListener: vi.fn() });
  const stop = receiveMainNavigation(vi.fn(), vi.fn());
  try {
    const target = { kind: "AnyLabel", label: "main" };
    const event = "devbox://open-main";
    const payload = { source: "terminal", text: "private selection" } as const;
    openMain(payload);
    await vi.waitFor(() => expect(useToasts.getState().items.at(-1)?.title).toContain("주 창"));
    expect(invoke).toHaveBeenCalledWith("plugin:event|listen", { event, target, handler: 1 }, undefined);
    expect(invoke).toHaveBeenCalledWith("plugin:event|emit_to", { event, target, payload }, undefined);
    expect(JSON.stringify(useToasts.getState().items)).not.toContain(payload.text);
  } finally {
    stop();
  }
});

test("a main host ignores popout navigation once documents are frozen for exit", () => {
  const run = vi.fn();
  const remove = useCommands.getState().register({ id: "go./tools", label: "도구 열기", run });
  const stop = receiveMainNavigation(vi.fn(), vi.fn());
  const request = () =>
    window.dispatchEvent(new CustomEvent("devbox://open-main", { detail: "go./tools", cancelable: true }));
  try {
    useDocuments.setState({ windowClosing: true });
    request();
    expect(run).not.toHaveBeenCalled();
    useDocuments.setState({ windowClosing: false });
    request();
    expect(run).toHaveBeenCalledOnce();
  } finally {
    stop();
    remove();
  }
  request();
  expect(run).toHaveBeenCalledOnce();
});

test("a nested popup does not send a selection to a different origin or a different daemon", () => {
  const dispatchEvent = vi.fn(() => false);
  const main = { location: new URL("https://other.invalid/"), name: "", focus: vi.fn(), dispatchEvent };
  vi.stubGlobal("opener", {
    location: new URL("/popout/agent/a", location.origin),
    name: "popout-agent-a",
    opener: main,
  });
  const input = { source: "editor", text: "private selection" } as const;
  openMain(input);
  expect(dispatchEvent).not.toHaveBeenCalled();
  main.location = new URL("/source?gateway=ws://other.invalid", location.origin);
  openMain(input);
  expect(dispatchEvent).not.toHaveBeenCalled();
  main.location = new URL("/source", location.origin);
  openMain(input);
  expect(dispatchEvent).toHaveBeenCalledOnce();
  expect(main.focus).toHaveBeenCalledOnce();
  expect(JSON.stringify(useToasts.getState().items)).not.toContain(input.text);
});

test("a popout request passes a permanent list but not a completion list", () => {
  const run = vi.fn();
  const remove = useCommands.getState().register({ id: "go./tools", label: "도구 열기", run });
  const stop = receiveMainNavigation(vi.fn(), vi.fn());
  const list = document.body.appendChild(document.createElement("div"));
  list.setAttribute("role", "listbox");
  const request = () =>
    window.dispatchEvent(new CustomEvent("devbox://open-main", { detail: "go./tools", cancelable: true }));
  try {
    request();
    expect(run).not.toHaveBeenCalled();
    list.setAttribute("data-inline", "true");
    request();
    expect(run).toHaveBeenCalledOnce();
  } finally {
    stop();
    remove();
    list.remove();
  }
});

test("an edited inline form is protected and stale, closing or disposed confirmations cannot run", () => {
  const secret = unkept();
  const agent = vi.fn();
  let prompt: MainNavigationPrompt | undefined;
  const stop = receiveMainNavigation(agent, (request) => {
    prompt = request;
  });
  const request = () => {
    window.dispatchEvent(new CustomEvent("devbox://open-main", { detail: { agent: "created" }, cancelable: true }));
    return prompt;
  };
  const old = history.state;
  try {
    const first = request()!;
    expect(first).toBeDefined();
    first.answer(false);
    const second = request()!;
    first.answer(true);
    history.replaceState({ __TSR_key: "changed" }, "");
    second.answer(true);
    expect(agent).not.toHaveBeenCalled();
    const third = request()!;
    useDocuments.setState({ windowClosing: true });
    third.answer(true);
    useDocuments.setState({ windowClosing: false });
    expect(agent).not.toHaveBeenCalled();
    const fourth = request()!;
    stop();
    fourth.answer(true);
    expect(agent).not.toHaveBeenCalled();
  } finally {
    stop();
    history.replaceState(old, "");
    secret.remove();
  }
});

test("main accepts only the selected text in memory, never a supplied tool or executable action", () => {
  const navigate = vi.fn();
  const agent = vi.fn();
  resetWorkbench();
  const stop = receiveMainNavigation(agent, vi.fn());
  const release = registerTransformsNavigation(navigate);
  const writes = vi.spyOn(Storage.prototype, "setItem");
  const request = (detail: unknown) =>
    window.dispatchEvent(new CustomEvent("devbox://open-main", { detail, cancelable: true }));
  try {
    request({ agent: "../../invalid" });
    request({ run: "../../not-a-run" });
    request({ source: "clipboard", text: "abc" });
    expect(agent).not.toHaveBeenCalled();
    expect(navigate).not.toHaveBeenCalled();
    expect(useWorkbench.getState().layout.tabs).toHaveLength(0);
    request({ run: "run-1" });
    expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "run", id: "run-1" });
    request({ agent: "created" });
    expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "agent", id: "created" });
    const text = '{"password":"fixture-private"}';
    request({ source: "editor", text, tool: "runner", path: "forbidden" });
    expect(navigate).toHaveBeenCalledExactlyOnceWith({ view: "transforms", tool: "json-format" });
    expect(useTransformHandoff.getState().pending).toMatchObject({ source: "editor", text });
    expect(writes).not.toHaveBeenCalled();
    expect(location.href).not.toContain("fixture-private");
  } finally {
    stop();
    release();
  }
});

test("a popout's new terminal request opens with its source, and anything else does nothing", () => {
  const open = vi.fn(async () => true);
  const stopHandler = handleNewTerminals({ open, choose: vi.fn() });
  const prompt = vi.fn();
  const stop = receiveMainNavigation(vi.fn(), prompt);
  const request = (newTerminal: unknown) =>
    window.dispatchEvent(new CustomEvent("devbox://open-main", { detail: { newTerminal }, cancelable: true }));
  try {
    for (const bad of [
      undefined,
      "term.new",
      1,
      { kind: "terminal", id: "../x" },
      { kind: "folder", path: "relative" },
      { kind: "command", command: "rm" },
    ])
      request(bad);
    expect(open).not.toHaveBeenCalled();
    request({ kind: "folder", path: "/owned/folder", command: "rm" });
    expect(open).toHaveBeenLastCalledWith({ source: { kind: "folder", path: "/owned/folder" } });
    request(null);
    expect(open).toHaveBeenLastCalledWith({ source: null });
    expect(prompt).not.toHaveBeenCalled();
  } finally {
    stop();
    stopHandler();
  }
});

test("while a secret is being typed nothing is made before the confirmation, and an empty field asks nothing", () => {
  const open = vi.fn(async () => true);
  const stopHandler = handleNewTerminals({ open, choose: vi.fn() });
  let prompt: MainNavigationPrompt | undefined;
  const stop = receiveMainNavigation(vi.fn(), (request) => {
    prompt = request;
  });
  const secret = unkept();
  try {
    openMainEvent({ newTerminal: null });
    expect(prompt).toMatchObject({
      title: "분리 창에서 요청한 새 터미널을 열까요?",
      confirmLabel: "새 터미널 열기",
      label: "새 터미널",
    });
    expect(open).not.toHaveBeenCalled();
    prompt!.answer(false);
    expect(open).not.toHaveBeenCalled();
    expect(secret.value).toBe("typed");
    openMainEvent({ newTerminal: null });
    prompt!.answer(true);
    expect(open).toHaveBeenCalledExactlyOnceWith({ source: null });
    prompt = undefined;
    secret.value = "";
    openMainEvent({ newTerminal: null });
    expect(prompt).toBeUndefined();
    expect(open).toHaveBeenCalledTimes(2);
  } finally {
    stop();
    stopHandler();
    secret.remove();
  }
});
test("the past conversations a popout asks for hide no secret that is being typed before the user agrees", () => {
  const run = vi.fn();
  const remove = useCommands.getState().register({ id: "agents.history", label: "지난 대화", run });
  const prompt = vi.fn();
  const stop = receiveMainNavigation(vi.fn(), prompt);
  const secret = unkept();
  try {
    openMainEvent("agents.history");
    expect(prompt).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ label: "지난 대화" }));
    expect(run).not.toHaveBeenCalled();
    prompt.mock.calls[0]![0].answer(true);
    expect(run).toHaveBeenCalledOnce();
    secret.value = "";
    openMainEvent("agents.history");
    expect(run).toHaveBeenCalledTimes(2);
  } finally {
    stop();
    remove();
    secret.remove();
  }
});

test("typing that stays with its pane is not unsaved input", () => {
  const open = vi.fn(async () => true);
  const stopHandler = handleNewTerminals({ open, choose: vi.fn() });
  const prompt = vi.fn();
  const main = document.body.appendChild(document.createElement("main"));
  const field = main.appendChild(document.createElement("textarea"));
  const stop = receiveMainNavigation(vi.fn(), prompt);
  try {
    field.dispatchEvent(new Event("input", { bubbles: true }));
    openMainEvent({ newTerminal: null });
    expect(prompt).not.toHaveBeenCalled();
    expect(open).toHaveBeenCalledOnce();
  } finally {
    stop();
    stopHandler();
    main.remove();
  }
});

test("another list asks only for typing in the list, and a task or an overlay never does", () => {
  resetWorkbench();
  const go = vi.fn();
  const palette = vi.fn();
  const removes = [
    useCommands.getState().register({ id: "go./notes", label: "노트 열기", run: go }),
    useCommands.getState().register({ id: "palette", label: "명령 팔레트", run: palette }),
  ];
  const prompt = vi.fn();
  const show = vi.fn();
  const stop = receiveMainNavigation(show, prompt);
  const list = document.body.appendChild(document.createElement("aside"));
  list.dataset.region = "list";
  const stash = list.appendChild(document.createElement("input"));
  const search = list.appendChild(document.createElement("input"));
  search.type = "search";
  const secret = unkept();
  try {
    search.dispatchEvent(new Event("input", { bubbles: true }));
    openMainEvent("go./notes");
    expect(go).toHaveBeenCalledOnce();
    stash.value = "later";
    stash.dispatchEvent(new Event("input", { bubbles: true }));
    // A secret being typed does not matter to an overlay.
    openMainEvent("palette");
    expect(palette).toHaveBeenCalledOnce();
    openMainEvent({ newAgent: null });
    expect(prompt).not.toHaveBeenCalled();
    // The form opens over the screen: the list the user typed in stays.
    expect(show).not.toHaveBeenCalled();
    useAgentsUi.getState().setCreating(false);
    openMainEvent("go./notes");
    expect(prompt).toHaveBeenCalledOnce();
    expect(go).toHaveBeenCalledOnce();
    prompt.mock.calls[0]![0].answer(false);
    secret.value = "";
    openMainEvent({ agent: "created" });
    // The question and its end, and no second question.
    expect(prompt).toHaveBeenCalledTimes(2);
    expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "agent", id: "created" });
  } finally {
    stop();
    for (const remove of removes) remove();
    list.remove();
    secret.remove();
    resetWorkbench();
  }
});
test("text from a popout asks first while the tools pane holds a connection or a run", () => {
  const send = vi.fn();
  const off = registerTransformsNavigation(send);
  let prompt: MainNavigationPrompt | undefined;
  const stop = receiveMainNavigation(vi.fn(), (request) => {
    prompt = request;
  });
  const live = document.body.appendChild(document.createElement("section"));
  live.setAttribute("data-live", "true");
  try {
    openMainEvent({ text: "selected", source: "log" });
    expect(prompt).toMatchObject({ confirmLabel: "변환 도구에서 열기" });
    expect(send).not.toHaveBeenCalled();
    prompt!.answer(false);
    prompt = undefined;
    live.remove();
    openMainEvent({ text: "selected", source: "log" });
    expect(prompt).toBeUndefined();
    expect(send).toHaveBeenCalledOnce();
  } finally {
    stop();
    off();
    live.remove();
    useTransformHandoff.setState({ pending: undefined });
  }
});

function openMainEvent(detail: unknown) {
  window.dispatchEvent(new CustomEvent("devbox://open-main", { detail, cancelable: true }));
}

test("an agent a popout asks for goes through the link of a moved section and stays behind a composition", () => {
  resetWorkbench();
  const stopInput = watchInput(window);
  const showAgent = vi.fn();
  const prompt = vi.fn();
  const stop = receiveMainNavigation(showAgent, prompt);
  const request = () =>
    window.dispatchEvent(new CustomEvent("devbox://open-main", { detail: { agent: "a1" }, cancelable: true }));
  const field = unkept("");
  try {
    openTarget({ kind: "run", id: "seen" });
    field.focus();
    fireEvent.compositionStart(field);
    fireEvent.input(field, { target: { value: "ㅎ" } });
    request();
    expect(prompt).not.toHaveBeenCalled();
    const { layout } = useWorkbench.getState();
    expect(layout.tabs).toHaveLength(2);
    expect(activePane(layout)).toEqual({ kind: "run", id: "seen" });
    fireEvent.compositionEnd(field);
    const dialog = document.body.appendChild(document.createElement("div"));
    dialog.setAttribute("role", "dialog");
    useWorkbench.setState({ layout: closePane(useWorkbench.getState().layout, "agent:a1") });
    request();
    expect(useWorkbench.getState().layout.tabs).toHaveLength(2);
    expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "run", id: "seen" });
    dialog.remove();
    // Something that would be lost and nothing in front: the question comes first, as before.
    request();
    expect(prompt).toHaveBeenCalledOnce();
    act(() => prompt.mock.calls[0]![0].answer(true));
    expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "agent", id: "a1" });
    expect(showAgent).not.toHaveBeenCalled();
  } finally {
    field.remove();
    stop();
    stopInput();
    resetWorkbench();
  }
});

test("the next waiting task a popout asks for stays behind a composition in a shell", () => {
  resetWorkbench();
  const stopInput = watchInput(window);
  agentCursor.next = () => "w1";
  const run = vi.fn();
  const remove = useCommands.getState().register({ id: "agents.nextWaiting", label: "다음 입력 대기", run });
  const stop = receiveMainNavigation(vi.fn(), vi.fn());
  const pane = document.body.appendChild(document.createElement("div"));
  pane.dataset.keyscope = "terminal";
  const field = pane.appendChild(document.createElement("textarea"));
  field.className = "xterm-helper-textarea";
  try {
    openTarget({ kind: "run", id: "seen" });
    field.focus();
    fireEvent.compositionStart(field);
    openMainEvent("agents.nextWaiting");
    const { layout } = useWorkbench.getState();
    expect(layout.tabs).toHaveLength(2);
    expect(activePane(layout)).toEqual({ kind: "run", id: "seen" });
    expect(document.activeElement).toBe(field);
    expect(run).not.toHaveBeenCalled();
    fireEvent.compositionEnd(field);
    openMainEvent("agents.nextWaiting");
    expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "agent", id: "w1" });
  } finally {
    pane.remove();
    remove();
    stop();
    stopInput();
    agentCursor.next = undefined;
    resetWorkbench();
  }
});

test("the next waiting task asked for by a popout takes the one preview tab, press after press", () => {
  resetWorkbench();
  const waiting = ["w1", "w2", "w3"];
  agentCursor.next = () => waiting.shift();
  const remove = useCommands.getState().register({ id: "agents.nextWaiting", label: "다음 입력 대기", run: vi.fn() });
  const stop = receiveMainNavigation(vi.fn(), vi.fn());
  try {
    for (const id of ["w1", "w2", "w3"]) {
      openMainEvent("agents.nextWaiting");
      expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "agent", id });
    }
    expect(useWorkbench.getState().layout.tabs).toHaveLength(1);
  } finally {
    remove();
    stop();
    agentCursor.next = undefined;
    resetWorkbench();
  }
});

test("the next waiting task asked for by a popout leads to its request, another task asked for does not", () => {
  resetWorkbench();
  useNotifications.getState().clear();
  agentCursor.next = () => "w1";
  const remove = useCommands.getState().register({ id: "agents.nextWaiting", label: "다음 입력 대기", run: vi.fn() });
  const stop = receiveMainNavigation(vi.fn(), vi.fn());
  const requested = (id: string) => renderHook(() => useRequested(id)).result.current?.position;
  try {
    for (const id of ["w1", "w2"])
      useNotifications
        .getState()
        .push({ key: `agent:${id}`, id, kind: "agent", title: "작업 · 입력 대기", body: "", request: 7 });
    openMainEvent("agents.nextWaiting");
    openMainEvent({ agent: "w2" });
    expect(requested("w1")).toBe(7);
    expect(requested("w2")).toBeUndefined();
    openMainEvent({ agent: "w2", request: 9 });
    expect(requested("w2")).toBe(9);
  } finally {
    remove();
    stop();
    agentCursor.next = undefined;
    useNotifications.getState().clear();
    resetWorkbench();
  }
});

test("a popout can open the changes of exactly one task, with no generic tab override", () => {
  resetWorkbench();
  const stop = receiveMainNavigation(vi.fn(), vi.fn());
  const previous = useAgentsUi.getState().detailTabs;
  try {
    useAgentsUi.getState().setDetailTab("chosen", "chat");
    openMainEvent({ agent: "chosen", view: "terminal" });
    expect(useAgentsUi.getState().detailTabs.chosen).toBe("chat");
    openMainEvent({ agent: "chosen", request: 13, view: "changes" });
    expect(useAgentsUi.getState().detailTabs.chosen).toBe("chat");
    openMainEvent({ agent: "chosen", view: "changes" });
    expect(useAgentsUi.getState().detailTabs.chosen).toBe("changes");
    openMainEvent({ agent: "../other", view: "changes" });
    expect(useAgentsUi.getState().detailTabs["../other"]).toBeUndefined();
  } finally {
    stop();
    useAgentsUi.setState({ detailTabs: previous });
    resetWorkbench();
  }
});
