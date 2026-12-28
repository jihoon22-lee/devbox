// Register module mocks before loading the terminal components.
import "./terminal-view-fixture";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { TooltipProvider, useToasts } from "../../ui";
import { activePane } from "../../workbench/layout";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { useCurrentProject } from "../projects/store";
import { setTerminalFont } from "../settings/preferences";
import { useBells } from "./focus";
import { TerminalCommands } from "./TerminalCommands";
import { TerminalView } from "./TerminalView";
import { mock } from "./terminal-view-fixture";
import { openShell, openShells, ShellScreen, shell } from "./test-shells";

const flush = async () => {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
};
const renderScreen = async (commands = false) => {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <TooltipProvider>
        {commands && <TerminalCommands />}
        <ShellScreen />
      </TooltipProvider>
    </QueryClientProvider>,
  );
  await flush();
};
beforeEach(() => {
  for (const list of [mock.terms, mock.links, mock.fits, mock.searches, mock.webgl, mock.callbacks]) list.length = 0;
  mock.create.mockClear();
  mock.client.call.mockClear();
  mock.openError = false;
  mock.webglError = false;
  for (const item of useToasts.getState().items) useToasts.getState().dismiss(item.id);
  localStorage.clear();
  resetWorkbench();
  window.history.replaceState({}, "", "/");
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe = vi.fn();
      disconnect = vi.fn();
    },
  );
  Object.defineProperty(document, "fonts", { configurable: true, value: { load: vi.fn().mockResolvedValue([]) } });
});
afterEach(() => vi.unstubAllGlobals());
test("selecting an existing split session focuses its real view, including selecting the same session again", async () => {
  useCurrentProject.getState().set(undefined);
  openShell("s1");
  openShell("s2", "right", "s1");
  openShell("s1", "tab");
  await renderScreen();
  const first = mock.terms[0],
    second = mock.terms[1];
  // The active pane takes the focus when the body starts.
  expect(first.focus).toHaveBeenCalledTimes(1);
  expect(second.focus).not.toHaveBeenCalled();
  await userEvent.click(screen.getByRole("button", { name: /s2.*bash/ }));
  expect(second.focus).toHaveBeenCalledTimes(1);
  await userEvent.click(screen.getByRole("button", { name: /s2.*bash/ }));
  expect(second.focus).toHaveBeenCalledTimes(2);
  act(() => second.events.key(new KeyboardEvent("keydown", { code: "KeyF", ctrlKey: true, shiftKey: true })));
  const search = screen.getByRole("textbox", { name: "터미널 검색" });
  expect(search).toHaveFocus();
  act(() => useBells.getState().ring("s2"));
  expect(second.focus).toHaveBeenCalledTimes(2);
  expect(search).toHaveFocus();
  expect(mock.terms).toHaveLength(2);
  expect(mock.links).toHaveLength(2);
  expect(first.dispose).not.toHaveBeenCalled();
  expect(second.dispose).not.toHaveBeenCalled();
});
test("a tab drawn again focuses the pane that was used last, not the one selected before", async () => {
  useCurrentProject.getState().set(undefined);
  openShell("s3");
  openShell("s1");
  openShell("s2", "right", "s1");
  await renderScreen();
  await userEvent.click(screen.getByRole("button", { name: /s2.*bash/ }));
  // The renderer fixture has no textarea; add one to exercise real browser focus
  // capture through the pane's frame.
  const input = document.createElement("textarea");
  document.querySelector('[data-terminal-session="s1"]')!.append(input);
  act(() => input.focus());
  expect(activePane(useWorkbench.getState().layout)).toEqual(shell("s1"));
  await userEvent.click(screen.getByRole("tab", { name: "s3" }));
  await flush();
  await userEvent.click(screen.getByRole("tab", { name: "s1 +1" }));
  await flush();
  expect(mock.terms).toHaveLength(5);
  expect(mock.terms[3].focus).toHaveBeenCalledTimes(1);
  expect(mock.terms[4].focus).not.toHaveBeenCalled();
});
test("a change of the scope attaches no shell again and keeps its screen", async () => {
  openShell("s1");
  openShell("s2", "right", "s1");
  await renderScreen();
  const screens = () => [...document.querySelectorAll("[data-terminal-session]")];
  const before = screens();
  for (const change of [
    () => useCurrentProject.getState().set("a"),
    () => useCurrentProject.getState().showUnlinked(),
    () => useCurrentProject.getState().set(undefined),
  ]) {
    await act(async () => change());
    await flush();
  }
  expect(screens()).toEqual(before);
  expect(screens()[0]).toBe(before[0]);
  expect(mock.terms).toHaveLength(2);
  expect(mock.links).toHaveLength(2);
  for (const term of mock.terms) expect(term.dispose).not.toHaveBeenCalled();
});
test("callbacks update without remount, raw binary remains bytes and cleanup owns one link", async () => {
  const first = vi.fn(),
    next = vi.fn();
  const view = render(<TerminalView id="t1" onBell={first} />);
  await flush();
  const term = mock.terms[0];
  expect(term.options.minimumContrastRatio).toBe(4.5);
  view.rerender(<TerminalView id="t1" onBell={next} />);
  act(() => {
    term.events.bell();
    term.events.binary(String.fromCharCode(128, 255));
  });
  expect(first).not.toHaveBeenCalled();
  expect(next).toHaveBeenCalledOnce();
  expect(mock.terms).toHaveLength(1);
  expect(mock.links[0].input).toHaveBeenCalledWith(new Uint8Array([128, 255]));
  view.unmount();
  expect(mock.links[0].dispose).toHaveBeenCalledOnce();
  expect(term.dispose).toHaveBeenCalledOnce();
});
test("read-only scaled view adopts attach grid without fit/input/paste/upstream resize", async () => {
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { readText: vi.fn().mockResolvedValue("secret") },
  });
  render(<TerminalView id="t1" readOnly scale={0.5} />);
  await flush();
  const term = mock.terms[0],
    link = mock.links[0];
  act(() => {
    link.options.sink.resize(132, 43);
    term.events.data("a");
    term.events.binary("b");
    term.events.resize({ cols: 20, rows: 10 });
    term.events.key(new KeyboardEvent("keydown", { code: "KeyV", ctrlKey: true, shiftKey: true }));
  });
  await flush();
  expect(term.resize).toHaveBeenCalledWith(132, 43);
  expect(mock.fits[0].fit).not.toHaveBeenCalled();
  expect(link.input).not.toHaveBeenCalled();
  expect(link.resize).not.toHaveBeenCalled();
  expect(navigator.clipboard.readText).not.toHaveBeenCalled();
});
test.each(["transfer", "ended"])("a writer waits for the other window and gives up its input on %s", async (state) => {
  const saved = Object.getOwnPropertyDescriptor(navigator, "locks");
  let allow!: () => void;
  const post = vi.fn();
  const close = vi.fn();
  let channel!: BroadcastChannel;
  vi.stubGlobal(
    "BroadcastChannel",
    class {
      constructor() {
        channel = this as unknown as BroadcastChannel;
      }
      postMessage = post;
      close = close;
    },
  );
  const request = vi.fn(async (_name: string, options: LockOptions, run: LockGrantedCallback) => {
    if (options.ifAvailable) return run(null);
    await new Promise<void>((accept) => {
      allow = accept;
    });
    return run({} as Lock);
  });
  Object.defineProperty(navigator, "locks", { configurable: true, value: { request } });
  try {
    const view = render(<TerminalView id="other" />);
    await flush();
    expect(mock.links[0].open).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "여기서 보기" }));
    expect(post).toHaveBeenCalledWith("take");
    allow();
    await flush();
    expect(mock.links[0].open).toHaveBeenCalledOnce();
    if (state === "ended") {
      await act(async () => mock.links[0].options.onState("ended"));
      expect(close).toHaveBeenCalledOnce();
    }
    await act(async () => channel.onmessage?.(new MessageEvent("message", { data: "take" })));
    expect(mock.links[0].suspend).toHaveBeenCalledOnce();
    expect(mock.terms[0].options.disableStdin).toBe(true);
    if (state === "ended") expect(screen.getByRole("status")).toHaveTextContent("터미널이 끝났습니다");
    view.unmount();
    expect(close).toHaveBeenCalledOnce();
  } finally {
    if (saved) Object.defineProperty(navigator, "locks", saved);
    else Reflect.deleteProperty(navigator, "locks");
  }
});
test("font load completing after teardown never opens or attaches a disposed terminal", async () => {
  let resolve!: () => void;
  document.fonts.load = vi.fn(
    () =>
      new Promise<FontFace[]>((r) => {
        resolve = () => r([]);
      }),
  );
  const view = render(<TerminalView id="t1" />);
  await flush();
  view.unmount();
  resolve();
  await flush();
  expect(mock.terms[0].open).not.toHaveBeenCalled();
  expect(mock.links[0].open).not.toHaveBeenCalled();
});
test("only a search request loads the addon, once per terminal even when reopened", async () => {
  const view = render(<TerminalView id="one" />);
  await flush();
  const search = (index: number) => {
    const key = new KeyboardEvent("keydown", { code: "KeyF", ctrlKey: true, shiftKey: true });
    act(() => mock.terms[index].events.key(key));
  };
  const input = () => screen.getByRole("textbox", { name: "터미널 검색" });
  expect(mock.searches).toHaveLength(0);
  search(0);
  expect(input()).toHaveFocus();
  expect(mock.terms[0].loadAddon).toHaveBeenCalledWith(mock.searches[0]);
  fireEvent.keyDown(input(), { key: "Escape" });
  search(0);
  expect(input()).toHaveFocus();
  expect(mock.searches).toHaveLength(1);
  view.rerender(<TerminalView id="two" />);
  await flush();
  search(0);
  expect(screen.queryByRole("textbox", { name: "터미널 검색" })).toBeNull();
  expect(mock.searches).toHaveLength(1);
  search(1);
  expect(mock.searches).toHaveLength(2);
  expect(mock.terms[1].loadAddon).toHaveBeenCalledWith(mock.searches[1]);
  fireEvent.change(input(), { target: { value: "row" } });
  expect(mock.searches[1].findNext).toHaveBeenCalledWith("row", { incremental: true });
  expect(mock.searches[0].findNext).not.toHaveBeenCalled();
});
test("DOM option skips WebGL and terminal search owns focus/Enter/Shift+Enter/Escape", async () => {
  window.history.replaceState({}, "", "/?renderer=dom");
  render(<TerminalView id="t1" />);
  await flush();
  expect(mock.webgl).toHaveLength(0);
  act(() => mock.terms[0].events.key(new KeyboardEvent("keydown", { code: "KeyF", ctrlKey: true, shiftKey: true })));
  const input = screen.getByRole("textbox", { name: "터미널 검색" });
  expect(input).toHaveFocus();
  expect(mock.terms[0].options.screenReaderMode).toBe(true);
  expect(screen.getByRole("button", { name: "다음" })).toBeDisabled();
  mock.searches[0].findNext.mockReturnValue(false);
  fireEvent.change(input, { target: { value: "row" } });
  expect(screen.getByText("일치하는 내용이 없습니다")).toBeVisible();
  fireEvent.keyDown(input, { key: "Enter", shiftKey: true });
  expect(mock.searches[0].findPrevious).toHaveBeenCalledWith("row");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(mock.searches[0].findNext).toHaveBeenCalledWith("row");
  fireEvent.keyDown(input, { key: "Escape" });
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(mock.terms[0].focus).toHaveBeenCalled();
});

test("a stalled font does not block the next view or erase its successful load", async () => {
  vi.useFakeTimers();
  let fail!: () => void;
  vi.mocked(document.fonts.load).mockImplementationOnce(
    () =>
      new Promise((_, reject) => {
        fail = () => reject(new Error("stalled"));
      }),
  );
  const view = render(<TerminalView id="first" />);
  try {
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1500);
    });
    view.rerender(<TerminalView id="second" />);
    await flush();
    expect(mock.terms[1].open).toHaveBeenCalledOnce();
    fail();
    await flush();
    view.rerender(<TerminalView id="third" />);
    await flush();
    expect(document.fonts.load).toHaveBeenCalledTimes(2);
    expect(mock.terms[2].open).toHaveBeenCalledOnce();
  } finally {
    view.unmount();
    vi.useRealTimers();
  }
});
test("font timeout opens fallback and late font readiness refits only a live view", async () => {
  vi.useFakeTimers();
  let resolve!: () => void;
  document.fonts.load = vi.fn(
    () =>
      new Promise<FontFace[]>((r) => {
        resolve = () => r([]);
      }),
  );
  const view = render(<TerminalView id="t1" />);
  await flush();
  expect(mock.terms[0].open).not.toHaveBeenCalled();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1500);
  });
  expect(mock.terms[0].open).toHaveBeenCalledOnce();
  const fits = mock.fits[0].fit.mock.calls.length;
  resolve();
  await flush();
  expect(mock.fits[0].fit).toHaveBeenCalledTimes(fits + 1);
  view.unmount();
  vi.useRealTimers();
});
test("late clipboard paste never reaches an unmounted view and rejected clipboard reports a toast", async () => {
  let resolve!: (text: string) => void;
  const readText = vi.fn(
    () =>
      new Promise<string>((r) => {
        resolve = r;
      }),
  );
  const writeText = vi.fn().mockRejectedValue(new Error("denied"));
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { readText, writeText } });
  const view = render(<TerminalView id="t1" />);
  // As in xterm, the textarea exists once open() returns.
  const term = mock.terms[0];
  term.open.mockImplementation((host: HTMLElement) => {
    term.textarea = document.createElement("textarea");
    host.append(term.textarea);
  });
  await flush();
  term.textarea.focus();
  mock.links[0].inputTarget = {};
  act(() => term.events.key(new KeyboardEvent("keydown", { code: "KeyC", ctrlKey: true, shiftKey: true })));
  await flush();
  expect(useToasts.getState().items.some((item) => item.title === "클립보드에 복사하지 못했습니다")).toBe(true);
  act(() => term.events.key(new KeyboardEvent("keydown", { code: "KeyV", ctrlKey: true, shiftKey: true })));
  await flush();
  view.unmount();
  resolve("secret");
  await flush();
  expect(term.paste).not.toHaveBeenCalled();
  expect(writeText).toHaveBeenCalledWith("selection");
});
test("shift_enter_sends_csi_u_and_other_enters_are_unchanged", async () => {
  render(<TerminalView id="t1" />);
  await flush();
  const term = mock.terms[0],
    link = mock.links[0];
  const press = (target: any, init: KeyboardEventInit, type = "keydown") => {
    const event = new KeyboardEvent(type, { key: "Enter", code: "Enter", cancelable: true, ...init });
    const stop = vi.spyOn(event, "stopPropagation");
    return {
      handled: target.events.key(event) === false,
      prevented: event.defaultPrevented,
      stopped: stop.mock.calls.length > 0,
    };
  };
  // Only Shift+Enter is taken over: default action and bubbling are stopped so the browser sends no \r too.
  expect(press(term, { shiftKey: true })).toEqual({ handled: true, prevented: true, stopped: true });
  expect(term.input).toHaveBeenCalledExactlyOnceWith("\x1b[13;2u", true);
  expect(link.input).toHaveBeenCalledExactlyOnceWith("\x1b[13;2u");
  for (const init of [
    {},
    { ctrlKey: true },
    { altKey: true },
    { ctrlKey: true, shiftKey: true },
    { metaKey: true, shiftKey: true },
    { shiftKey: true, isComposing: true },
    { shiftKey: true, keyCode: 229 },
  ])
    expect(press(term, init)).toEqual({ handled: false, prevented: false, stopped: false });
  expect(press(term, { shiftKey: true }, "keyup")).toEqual({ handled: false, prevented: false, stopped: false });
  // The link's attach result says tmux is older than 3.5: Shift+Enter stays xterm's Enter.
  link.extendedKeys = false;
  expect(press(term, { shiftKey: true })).toEqual({ handled: false, prevented: false, stopped: false });
  expect(term.input).toHaveBeenCalledOnce();
  expect(link.input).toHaveBeenCalledOnce();
  // A preview never sends input.
  render(<TerminalView id="t2" readOnly />);
  await flush();
  expect(press(mock.terms[1], { shiftKey: true })).toEqual({ handled: false, prevented: false, stopped: false });
  expect(mock.terms[1].input).not.toHaveBeenCalled();
  expect(mock.links[1].input).not.toHaveBeenCalled();
});
test("scale changes preserve one renderer/link and WebGL context loss disposes its addon", async () => {
  const view = render(<TerminalView id="t1" readOnly scale={0.5} />);
  await flush();
  view.rerender(<TerminalView id="t1" readOnly scale={0.25} />);
  expect(mock.terms).toHaveLength(1);
  expect(mock.links).toHaveLength(1);
  act(() => mock.callbacks[0]!());
  expect(mock.webgl[0].dispose).toHaveBeenCalledOnce();
});
test("invalid/blocked font preferences remain usable", async () => {
  localStorage.setItem("devbox.terminalFont", "NaN");
  const view = render(<TerminalView id="t1" />);
  await flush();
  expect(mock.terms[0].options.fontSize).toBe(13);
  view.unmount();
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
    throw new Error("denied");
  });
  render(<TerminalView id="t2" />);
  await flush();
  expect(mock.terms[1].options.fontSize).toBe(13);
});

test("returning to a terminal reuses a loaded font but creates an independent attachment", async () => {
  const view = render(<TerminalView id="one" />);
  await flush();
  view.rerender(<TerminalView id="two" />);
  await flush();
  view.rerender(<TerminalView id="one" />);
  await flush();
  expect(document.fonts.load).toHaveBeenCalledOnce();
  expect(mock.terms).toHaveLength(3);
  for (const i of [0, 1]) expect(mock.links[i].dispose).toHaveBeenCalledOnce();
  expect(mock.links[2].open).toHaveBeenCalledOnce();
});
test("font failure does not poison a later attempt", async () => {
  vi.mocked(document.fonts.load).mockRejectedValueOnce(new Error("font not available"));
  const view = render(<TerminalView id="one" />);
  await flush();
  view.rerender(<TerminalView id="two" />);
  await flush();
  expect(document.fonts.load).toHaveBeenCalledTimes(2);
  expect(mock.links[1].open).toHaveBeenCalledOnce();
});
test("changing session while its font loads disposes the old link and only opens the new session", async () => {
  const resolves: (() => void)[] = [];
  document.fonts.load = vi.fn(() => new Promise<FontFace[]>((r) => resolves.push(() => r([]))));
  const view = render(<TerminalView id="t1" />);
  await flush();
  view.rerender(<TerminalView id="t2" />);
  await flush();
  resolves[0]!();
  expect(resolves).toHaveLength(1);
  await flush();
  expect(mock.links[0].dispose).toHaveBeenCalledOnce();
  expect(mock.links[0].open).not.toHaveBeenCalled();
  expect(mock.links[1].open).toHaveBeenCalledOnce();
  expect(mock.terms[0].open).not.toHaveBeenCalled();
});
test("renderer initialization failure shows lost state and tears down owned resources once", async () => {
  mock.openError = true;
  const view = render(<TerminalView id="t1" />);
  await flush();
  expect(screen.getByRole("status")).toHaveTextContent("연결 끊김 · 입력 전송 안 됨");
  expect(mock.links[0].dispose).toHaveBeenCalledOnce();
  expect(mock.links[0].open).not.toHaveBeenCalled();
  expect(mock.terms[0].dispose).toHaveBeenCalledOnce();
  view.unmount();
  expect(mock.terms[0].dispose).toHaveBeenCalledOnce();
});
test("WebGL construction failure falls back to the opened DOM terminal", async () => {
  mock.webglError = true;
  render(<TerminalView id="t1" />);
  await flush();
  expect(mock.terms[0].open).toHaveBeenCalledOnce();
  expect(mock.links[0].open).toHaveBeenCalledOnce();
  expect(screen.queryByRole("status")).toBeNull();
});

test("settings font preference updates all live views while terminal zoom stays local", async () => {
  render(
    <>
      <TerminalView id="font-a" />
      <TerminalView id="font-b" />
    </>,
  );
  await flush();
  const [first, second] = mock.terms.slice(-2);
  act(() => setTerminalFont(18));
  expect(first.options.fontSize).toBe(18);
  expect(second.options.fontSize).toBe(18);
  const key = new KeyboardEvent("keydown", { code: "Equal", key: "+", ctrlKey: true, cancelable: true });
  act(() => first.events.key(key));
  expect(first.options.fontSize).toBe(19);
  expect(second.options.fontSize).toBe(18);
  expect(localStorage.getItem("devbox.terminalFont")).toBe("19");
});

test("readable old font storage cannot override the live or newly opened font after a quota failure", async () => {
  localStorage.setItem("devbox.terminalFont", "13");
  const view = render(<TerminalView id="quota-a" />);
  await flush();
  const first = mock.terms.at(-1);
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("quota");
  });
  act(() => setTerminalFont(22));
  expect(first.options.fontSize).toBe(22);
  view.rerender(
    <>
      <TerminalView id="quota-a" />
      <TerminalView id="quota-b" />
    </>,
  );
  await flush();
  expect(mock.terms.at(-1).options.fontSize).toBe(22);
  expect(localStorage.getItem("devbox.terminalFont")).toBe("13");
});

test.each(["KeyT", "KeyE"])("a new tab/split uses the daemon's folder (%s)", async (code) => {
  useCurrentProject.getState().set(undefined);
  openShell("s1");
  await renderScreen(true);
  fireEvent.keyDown(window, { code, ctrlKey: true, shiftKey: true });
  await flush();
  expect(mock.client.call).toHaveBeenCalledWith("terminal.current_directory", { id: "s1" });
  expect(mock.create).toHaveBeenCalledWith({
    projectId: null,
    cwd: "/daemon/says",
    title: null,
    command: null,
    attachZellij: null,
  });
});

test("the view registers no handler for folders printed to the screen (OSC 7)", async () => {
  render(<TerminalView id="t1" />);
  await flush();
  expect(mock.terms[0].oscCodes).not.toContain(7);
});
test("a shell that is ready late takes no keyboard its pane no longer holds", async () => {
  let ready!: () => void;
  Object.defineProperty(document, "fonts", {
    configurable: true,
    value: { load: vi.fn(() => new Promise<void>((done) => (ready = done))) },
  });
  let held = false;
  const view = render(<TerminalView id="t1" focusRequest={1} mayFocus={() => held} />);
  await vi.waitFor(() => expect(ready).toBeDefined());
  await act(async () => ready());
  await flush();
  const term = mock.terms[0];
  expect(term.open).toHaveBeenCalled();
  expect(term.focus).not.toHaveBeenCalled();
  view.rerender(<TerminalView id="t1" focusRequest={2} mayFocus={() => held} />);
  expect(term.focus).not.toHaveBeenCalled();
  held = true;
  view.rerender(<TerminalView id="t1" focusRequest={3} mayFocus={() => held} />);
  expect(term.focus).toHaveBeenCalledOnce();
});
test("a connection that is already lost removes no pane before the screen hears of it", async () => {
  openShell("gone");
  // The client changes at once; the context that says "ready" follows.
  mock.client.state = "reconnecting";
  try {
    await renderScreen();
    expect(openShells()).toEqual([["gone"]]);
  } finally {
    mock.client.state = "ready";
  }
});
