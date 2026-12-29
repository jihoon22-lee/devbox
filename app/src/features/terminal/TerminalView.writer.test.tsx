import { act, fireEvent, render, screen } from "@testing-library/react";
import { FitAddon } from "@xterm/addon-fit";
import type { StreamHandlers } from "../../rpc/client-streams";
import { advance, installTerminalClient, warnings } from "./ime-view-fixture";
import { TerminalLink } from "./link";
import type { TerminalViewProps } from "./TerminalView";

const previous = Object.getOwnPropertyDescriptor(navigator, "locks");
afterEach(() => {
  if (previous) Object.defineProperty(navigator, "locks", previous);
  else Reflect.deleteProperty(navigator, "locks");
});

async function fixture(available: boolean | "pending", props: Omit<TerminalViewProps, "id"> = {}) {
  const post = vi.fn();
  let channel!: BroadcastChannel;
  let allow!: () => void;
  vi.stubGlobal(
    "BroadcastChannel",
    class {
      constructor() {
        channel = this as unknown as BroadcastChannel;
      }
      postMessage = post;
      close() {}
    },
  );
  const released = vi.fn();
  const request = vi.fn(async (_name: string, options: LockOptions, run: LockGrantedCallback) => {
    if (options.ifAvailable && !available) return run(null);
    if (!options.ifAvailable || available === "pending") {
      await new Promise<void>((resolve, reject) => {
        allow = resolve;
        options.signal?.addEventListener("abort", () => reject(options.signal?.reason));
      });
    }
    try {
      await run({} as Lock);
    } finally {
      released();
    }
  });
  Object.defineProperty(navigator, "locks", { configurable: true, value: { request } });
  const streams: Array<{ handlers: StreamHandlers; write: ReturnType<typeof vi.fn> }> = [];
  const endAndWait = vi.fn<() => Promise<void>>().mockResolvedValue(undefined);
  let pending: Promise<void> | undefined;
  const { Terminal, TerminalView } = installTerminalClient({
    state: "ready",
    onState: () => () => {},
    async openStream(_method: string, _params: unknown, handlers: StreamHandlers) {
      const write = vi.fn();
      streams.push({ handlers, write });
      if (pending) await pending;
      return { streamId: 1, end: handlers.onEnd, endAndWait, write };
    },
  });
  const opened = vi.spyOn(Terminal.prototype, "open");
  const focus = vi.spyOn(Terminal.prototype, "focus");
  const renderTab = (show = true, id = "shared") => (
    <>
      {show && <TerminalView id={id} {...props} />}
      <textarea aria-label="지시" />
      <button type="button">다른 버튼</button>
    </>
  );
  const view = render(renderTab());
  await advance();
  const term = opened.mock.contexts[0];
  if (!(term instanceof Terminal)) throw new Error("Expected a terminal");
  const requestHandoff = () => channel.onmessage?.(new MessageEvent("message", { data: "take" }));
  const leave = async (finishAttach?: () => Promise<void>) => {
    await act(async () => requestHandoff());
    await finishAttach?.();
    expect(screen.getByRole("status")).toHaveTextContent("다른 창에서 사용 중입니다");
  };
  const resume = async () => act(async () => allow());
  const grant = async () => {
    await resume();
    await advance(5);
    expect(screen.queryByRole("status")).toBeNull();
  };
  function take() {
    const button = screen.getByRole("button", { name: "여기서 보기" });
    button.focus();
    fireEvent.click(button);
    expect(post).toHaveBeenLastCalledWith("take");
  }
  return {
    request,
    released,
    opened,
    focus,
    area: term.textarea!,
    other: screen.getByLabelText("지시"),
    streams,
    endAndWait,
    leave,
    requestHandoff,
    deferAttach() {
      let release!: () => void;
      pending = new Promise<void>((resolve) => {
        release = resolve;
      });
      return async () => act(async () => release());
    },
    grant,
    resume,
    take,
    post,
    term,
    show: (visible: boolean, id?: string) => view.rerender(renderTab(visible, id)),
  };
}

test.each([true, "pending"] as const)("the writer request overlaps xterm setup (grant: %s)", async (grant) => {
  const fit = vi.spyOn(FitAddon.prototype, "fit");
  vi.spyOn(FitAddon.prototype, "proposeDimensions").mockReturnValue({ cols: 103, rows: 37 });
  const open = vi.spyOn(TerminalLink.prototype, "open");
  const input = vi.spyOn(TerminalLink.prototype, "input");
  const f = await fixture(grant, { autoFocus: true });
  expect(f.request).toHaveBeenCalledOnce();
  expect(f.request).toHaveBeenCalledBefore(f.opened);
  expect(f.opened).toHaveBeenCalledBefore(fit);
  if (grant === "pending") {
    expect(f.area.closest("[inert]")).not.toBeNull();
    expect(open).not.toHaveBeenCalled();
    expect(f.focus).not.toHaveBeenCalled();
    fireEvent.keyDown(f.area, { key: "a", code: "KeyA", keyCode: 65 });
    expect(input).not.toHaveBeenCalled();
    await f.grant();
  }
  expect(f.area.closest("[inert]")).toBeNull();
  expect(fit).toHaveBeenCalledBefore(open);
  expect(open).toHaveBeenCalledExactlyOnceWith(103, 37);
  expect(f.focus).toHaveBeenCalledOnce();
  expect(f.area).toHaveFocus();
  expect(f.streams).toHaveLength(1);
  expect(f.streams[0]!.write).not.toHaveBeenCalled();
});

test("a direct grant starts the attachment before xterm remeasures its accessible rows for input", async () => {
  // jsdom has no cell dimensions. Let xterm measure its 32-character sample as 8 × 16 px per cell.
  vi.stubGlobal("OffscreenCanvas", undefined);
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(256);
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(16);
  vi.spyOn(FitAddon.prototype, "proposeDimensions").mockReturnValue({ cols: 103, rows: 37 });
  const f = await fixture("pending", { autoFocus: true });
  const rows = f.term.element!.querySelectorAll<HTMLElement>(".xterm-accessibility-tree > [role=listitem]");
  expect(rows).toHaveLength(37);
  expect(rows[0]!.style.height).toBe("16px");
  expect(f.area.readOnly).toBe(true);
  expect(f.streams).toHaveLength(0);
  const connected = f.deferAttach();
  const editableAtFocus = vi.fn(() => !f.area.readOnly);
  f.area.addEventListener("focus", editableAtFocus, { once: true });
  let measuredBeforeAttach = 0;
  for (const row of rows) {
    const rect = row.getBoundingClientRect.bind(row);
    vi.spyOn(row, "getBoundingClientRect").mockImplementation(() => {
      if (!f.streams.length) measuredBeforeAttach++;
      return rect();
    });
  }
  await f.resume();
  expect(f.streams).toHaveLength(1);
  expect(f.area).toHaveFocus();
  expect(editableAtFocus).toHaveReturnedWith(true);
  await connected();
  expect(measuredBeforeAttach).toBe(0);
});

test("failed xterm setup releases an early writer without attaching or taking focus", async () => {
  vi.spyOn(FitAddon.prototype, "fit").mockImplementationOnce(() => {
    throw new Error("fit failed");
  });
  const f = await fixture(true, { autoFocus: true });
  expect(screen.getByRole("status")).toHaveTextContent("연결 끊김");
  expect(f.request).toHaveBeenCalledOnce();
  expect(f.released).toHaveBeenCalledOnce();
  expect(f.streams).toHaveLength(0);
  expect(f.focus).not.toHaveBeenCalled();
});

test("a first grant after teardown releases the writer without reviving the tab", async () => {
  const f = await fixture("pending", { autoFocus: true });
  f.show(false);
  await f.resume();
  expect(f.released).toHaveBeenCalledOnce();
  expect(f.streams).toHaveLength(0);
  expect(f.focus).not.toHaveBeenCalled();
});

test.each([{ focusRequest: 1 }, { autoFocus: true }])("giving input back does not repeat %j", async (props) => {
  const f = await fixture(true, props);
  expect(f.area).toHaveFocus();
  await f.leave();
  f.other.focus();
  await f.grant();
  expect(f.other).toHaveFocus();
  fireEvent.keyDown(document.activeElement!, { key: "Enter", code: "Enter", keyCode: 13 });
  expect(f.streams[1]?.write).not.toHaveBeenCalled();
});

test("a first focus request still waiting for a writer respects a move into the composer", async () => {
  const f = await fixture(false, { focusRequest: 1 });
  f.other.focus();
  await f.grant();
  expect(f.other).toHaveFocus();
});

test("a handoff closes search and marks input unavailable while streamClose is pending", async () => {
  const f = await fixture(true, { autoFocus: true });
  let finish!: () => void;
  const closed = new Promise<void>((resolve) => {
    finish = resolve;
  });
  f.endAndWait.mockReturnValueOnce(closed);
  fireEvent.keyDown(f.area, { code: "KeyF", ctrlKey: true, shiftKey: true });
  expect(screen.getByLabelText("터미널 검색")).toHaveFocus();
  await act(async () => f.requestHandoff());
  expect(f.endAndWait).toHaveBeenCalledOnce();
  expect(f.released).not.toHaveBeenCalled();
  expect(f.area.readOnly).toBe(true);
  expect.soft(screen.queryByRole("status")).toHaveTextContent("다른 창으로 넘기는 중 · 입력 전송 안 됨");
  expect.soft(screen.queryByLabelText("터미널 검색")).toBeNull();
  expect.soft(f.area.closest("[inert]")).not.toBeNull();
  expect(screen.queryByRole("button", { name: "여기서 보기" })).toBeNull();
  await act(async () => finish());
  expect(f.released).toHaveBeenCalledOnce();
  expect(screen.getByRole("status")).toHaveTextContent("다른 창에서 사용 중입니다");
  expect(f.area.closest("[inert]")).not.toBeNull();
});

test.each(["take", "unmount"])("an unconfirmed final input warns once after %s", async (how) => {
  const f = await fixture(true);
  f.endAndWait.mockRejectedValueOnce(new Error("private input"));
  if (how === "take") await f.leave();
  else f.show(false);
  await advance();
  expect(f.released).toHaveBeenCalledOnce();
  expect(warnings()).toEqual(["마지막 입력의 전달 여부를 확인하지 못했습니다"]);
});

test("a waiting terminal leaves the take button reachable and becomes interactive before focus", async () => {
  const f = await fixture(false);
  const host = f.term.element!.parentElement!;
  expect(host).toHaveAttribute("inert");
  expect(screen.getByRole("button", { name: "여기서 보기" }).closest("[inert]")).toBeNull();
  const inertAtFocus = vi.fn(() => f.area.closest("[inert]"));
  f.area.addEventListener("focus", inertAtFocus, { once: true });
  f.take();
  expect(host).toHaveAttribute("inert");
  const connected = f.deferAttach();
  await f.resume();
  expect(inertAtFocus).toHaveReturnedWith(null);
  expect(f.area).toHaveFocus();
  await connected();
  expect(host).not.toHaveAttribute("inert");
});

test("an explicit take moves focus from the button even though the pane no longer holds it", async () => {
  const f = await fixture(false, { mayFocus: () => false });
  f.take();
  await f.grant();
  expect(f.area).toHaveFocus();
  fireEvent.keyDown(f.area, { key: "a", code: "KeyA", keyCode: 65 });
  expect(f.streams[0]!.write).toHaveBeenCalledExactlyOnceWith(new TextEncoder().encode("a"));
  await f.leave();
  f.other.focus();
  await f.grant();
  expect(f.other).toHaveFocus();
});

test.each(["button", "input"])("a take waiting on another window respects a move to a different %s", async (to) => {
  const f = await fixture(false, { focusRequest: 1 });
  f.take();
  const focused = to === "button" ? screen.getByRole("button", { name: "다른 버튼" }) : f.other;
  focused.focus();
  await f.grant();
  expect(focused).toHaveFocus();
});

test("only the first mount in an agent popout asks the other window to release its writer", async () => {
  window.history.replaceState({}, "", "/popout/agent/task?renderer=dom");
  const f = await fixture(false);
  expect(f.post).toHaveBeenCalledExactlyOnceWith("take");
  await f.grant();
  f.show(false);
  await advance();
  f.show(true);
  await advance();
  expect(f.post).toHaveBeenCalledOnce();
  f.take();
  expect(f.post).toHaveBeenCalledTimes(2);
});

test.each([
  { kind: "pending text", old: "old", next: "new", queued: true },
  { kind: "parsed CSI", old: "\x1b[", next: "31mnew", queued: false },
  { kind: "pending OSC", old: "\x1b]2;unfinished", next: "new", queued: true },
])("the next screen starts clean after $kind", async ({ old, next, queued }) => {
  const f = await fixture(true);
  const credit = vi.fn();
  f.streams[0]!.handlers.onData(new TextEncoder().encode(old), credit);
  if (!queued) await advance();
  await f.leave();
  await f.grant();
  const renewed = vi.fn();
  f.streams[1]!.handlers.onData(new TextEncoder().encode(next), renewed);
  await advance();
  expect(f.term.buffer.active.getLine(0)?.translateToString(true)).toBe(next);
  expect(credit).toHaveBeenCalledTimes(queued ? 0 : 1);
  expect(renewed).toHaveBeenCalledOnce();
});

test("a pending selection does not transfer focus to a replacement session", async () => {
  const f = await fixture(false, { focusRequest: 1 });
  const before = document.activeElement;
  f.show(true, "replacement");
  await advance();
  await f.grant();
  expect(document.activeElement).toBe(before);
});

test("queued terminal replies cannot reach the next writer or claim user input was dropped", async () => {
  const f = await fixture(true);
  const credit = vi.fn();
  f.streams[0]!.handlers.onData(new TextEncoder().encode("\x1b[5n"), credit);
  await f.leave();
  await f.resume();
  expect(f.streams).toHaveLength(1);
  await advance();
  expect(f.streams).toHaveLength(2);
  expect(f.streams[1]!.write).not.toHaveBeenCalled();
  expect(credit).not.toHaveBeenCalled();
  expect(warnings()).toEqual([]);
});

const dropped = "연결이 끊겨 입력을 보내지 못했습니다";
const unsent = "조합 중인 글자를 보내지 못했습니다. 입력 내용을 다시 확인해 주세요";
test.each(["compositionend", "229"])("the first attach warns once for %s and never replays it", async (mode) => {
  const f = await fixture("pending", { autoFocus: true });
  const connected = f.deferAttach();
  await f.resume();
  expect(f.area).toHaveFocus();
  if (mode === "229") {
    fireEvent.keyDown(f.area, { key: "Process", keyCode: 229, code: "Digit2" });
    f.area.value += "2";
  } else {
    fireEvent.compositionStart(f.area);
    fireEvent.compositionUpdate(f.area, { data: "한" });
    f.area.value += "한";
    await advance();
    fireEvent.compositionEnd(f.area, { data: "한" });
  }
  await advance();
  await connected();
  expect(f.streams).toHaveLength(1);
  expect(f.streams[0]!.write).not.toHaveBeenCalled();
  expect.soft(warnings()).toEqual([dropped]);
  fireEvent.keyDown(f.area, { key: "a", code: "KeyA", keyCode: 65 });
  await advance();
  expect(f.streams[0]!.write).toHaveBeenCalledExactlyOnceWith(new TextEncoder().encode("a"));
  expect(warnings()).toEqual([dropped]);
});

test.each(["compositionend", "229"])("a take before the %s callback warns once and sends nothing", async (mode) => {
  const f = await fixture(true, { autoFocus: true });
  if (mode === "229") {
    fireEvent.keyDown(f.area, { key: "Process", keyCode: 229, code: "Digit2" });
    f.area.value += "2";
  } else {
    fireEvent.compositionStart(f.area);
    fireEvent.compositionUpdate(f.area, { data: "한" });
    f.area.value += "한";
    await advance();
    fireEvent.compositionEnd(f.area, { data: "한" });
  }
  await f.leave();
  await advance();
  await f.grant();
  expect(f.streams).toHaveLength(2);
  for (const stream of f.streams) expect(stream.write).not.toHaveBeenCalled();
  expect(warnings()).toEqual([unsent]);
  fireEvent.keyDown(f.area, { key: "a", code: "KeyA", keyCode: 65 });
  expect(f.streams[1]!.write).toHaveBeenCalledExactlyOnceWith(new TextEncoder().encode("a"));
});

test("a take after a sent syllable and an empty edit stays quiet", async () => {
  const f = await fixture(true, { autoFocus: true });
  fireEvent.compositionStart(f.area);
  fireEvent.compositionUpdate(f.area, { data: "한" });
  f.area.value = "한";
  fireEvent.compositionEnd(f.area, { data: "한" });
  await advance();
  fireEvent.compositionStart(f.area);
  fireEvent.compositionEnd(f.area, { data: "" });
  await f.leave();
  await advance();
  await f.grant();
  expect(f.streams[0]!.write).toHaveBeenCalledExactlyOnceWith(new TextEncoder().encode("한"));
  expect(f.streams[1]!.write).not.toHaveBeenCalled();
  expect(warnings()).toEqual([]);
});

test("a take from inside the IME data callback does not report the delivered edit", async () => {
  const f = await fixture(true, { autoFocus: true });
  f.term.onData(f.requestHandoff);
  fireEvent.keyDown(f.area, { key: "Process", keyCode: 229, code: "Digit2" });
  f.area.value += "2";
  await advance();
  expect(screen.getByRole("status")).toHaveTextContent("다른 창에서 사용 중입니다");
  await f.grant();
  expect(f.streams[0]!.write).toHaveBeenCalledExactlyOnceWith(new TextEncoder().encode("2"));
  expect(f.streams[1]!.write).not.toHaveBeenCalled();
  expect(warnings()).toEqual([]);
});

test("independent data between the 229 timers cannot consume a live edit", async () => {
  const f = await fixture(true, { autoFocus: true });
  f.area.parentElement!.addEventListener("keydown", () => setTimeout(() => f.term.input("x"), 0), {
    capture: true,
    once: true,
  });
  fireEvent.keyDown(f.area, { key: "Process", keyCode: 229, code: "Digit2" });
  f.area.value += "2";
  await advance();
  expect(f.streams[0]!.write.mock.calls.map(([bytes]) => new TextDecoder().decode(bytes))).toEqual(["x", "2"]);
  expect(warnings()).toEqual([]);
});

test("queued edits share a single warning without hiding early keys during the next take", async () => {
  const f = await fixture(true, { autoFocus: true });
  for (const digit of ["2", "3"]) {
    fireEvent.keyDown(f.area, { key: "Process", keyCode: 229, code: `Digit${digit}` });
    f.area.value += digit;
  }
  await f.leave();
  const connected = f.deferAttach();
  f.take();
  await f.resume();
  await advance();
  expect(warnings()).toEqual([unsent]);
  fireEvent.keyDown(f.area, { key: "a", code: "KeyA", keyCode: 65 });
  await connected();
  expect(warnings()).toEqual([unsent, dropped]);
  for (const stream of f.streams) expect(stream.write).not.toHaveBeenCalled();
});

test.each([false, true])(
  "each take before live gets its own status and warning (previously live: %s)",
  async (live) => {
    const f = await fixture(live);
    if (live) await f.leave();
    const first = f.deferAttach();
    f.take();
    await f.resume();
    await advance();
    fireEvent.keyDown(f.area, { key: "a", code: "KeyA", keyCode: 65 });
    expect(warnings()).toEqual([dropped]);
    await f.leave(first);
    const second = f.deferAttach();
    f.take();
    await f.resume();
    await advance();
    expect.soft(screen.getByRole("status")).toHaveTextContent("다시 연결 중");
    fireEvent.keyDown(f.area, { key: "b", code: "KeyB", keyCode: 66 });
    fireEvent.keyDown(f.area, { key: "Enter", code: "Enter", keyCode: 13 });
    expect(warnings()).toEqual([dropped, dropped]);
    await second();
    expect(screen.queryByRole("status")).toBeNull();
    for (const stream of f.streams) expect(stream.write).not.toHaveBeenCalled();
  },
);

test.each(["before", "after"])("a key %s a queued reply after FIN still gets the warning", async (when) => {
  const f = await fixture(true, { autoFocus: true });
  const first = f.streams[0]!;
  first.handlers.onData(new TextEncoder().encode("\x1b[5n"), vi.fn());
  act(() => first.handlers.onEnd());
  if (when === "after") await advance();
  expect(warnings()).toEqual([]);
  fireEvent.keyDown(f.area, { key: "a", code: "KeyA", keyCode: 65 });
  expect(warnings()).toEqual([dropped]);
  await advance(110);
  expect(f.streams).toHaveLength(2);
  for (const stream of f.streams) expect(stream.write).not.toHaveBeenCalled();
});

test("a key in a suspended window cannot spend the next writer's warning", async () => {
  const f = await fixture(true, { autoFocus: true });
  await f.leave();
  fireEvent.keyDown(f.area, { key: "a", code: "KeyA", keyCode: 65 });
  expect(warnings()).toEqual([]);
  const connected = f.deferAttach();
  f.take();
  await f.resume();
  fireEvent.keyDown(f.area, { key: "b", code: "KeyB", keyCode: 66 });
  expect(warnings()).toEqual([dropped]);
  await connected();
  for (const stream of f.streams) expect(stream.write).not.toHaveBeenCalled();
});

test("early keys during a take warn once and never replay in the next stream", async () => {
  const f = await fixture(false);
  const connected = f.deferAttach();
  f.take();
  await f.resume();
  expect(f.area).toHaveFocus();
  expect.soft(f.area.readOnly).toBe(true);
  fireEvent.keyDown(f.area, { key: "a", code: "KeyA", keyCode: 65 });
  fireEvent.keyDown(f.area, { key: "Enter", code: "Enter", keyCode: 13 });
  expect(warnings()).toEqual([dropped]);
  await connected();
  expect(f.area.readOnly).toBe(false);
  fireEvent.keyDown(f.area, { key: "b", code: "KeyB", keyCode: 66 });
  expect(f.streams[0]!.write).toHaveBeenCalledExactlyOnceWith(new TextEncoder().encode("b"));
});

test("a key before attachment cannot bypass the next composition's Enter guard", async () => {
  const f = await fixture(false);
  const connected = f.deferAttach();
  f.take();
  await f.resume();
  fireEvent.keyDown(f.area, { key: "a", code: "KeyA", keyCode: 65 });
  await connected();
  fireEvent.compositionStart(f.area);
  fireEvent.compositionUpdate(f.area, { data: "한" });
  f.area.value = "한";
  // Enter can arrive before xterm has recorded the composition's end offset.
  fireEvent.keyDown(f.area, { key: "Enter", code: "Enter", keyCode: 13 });
  await advance();
  expect(f.streams[0]!.write).not.toHaveBeenCalled();
  expect(warnings()).toEqual([dropped]);
});

test("the parser cannot complete a split UTF-8 character across attachments", async () => {
  const f = await fixture(true);
  const bytes = new TextEncoder().encode("한x");
  f.streams[0]!.handlers.onData(bytes.slice(0, 2), vi.fn());
  await advance();
  await f.leave();
  await f.grant();
  f.streams[1]!.handlers.onData(bytes.slice(2), vi.fn());
  await advance();
  expect(f.term.buffer.active.getLine(0)?.translateToString(true)).toBe("x");
});

test("the first erase on return preserves fresh history even when the old erase was still queued", async () => {
  const f = await fixture(true);
  const encoder = new TextEncoder();
  f.streams[0]!.handlers.onData(encoder.encode("\x1b[2Jold"), vi.fn());
  await f.leave();
  await f.grant();
  const prefix = Array.from({ length: f.term.rows + 3 }, (_, i) => `row-${i}`);
  const next = [...prefix, "\x1b[H\x1b[2Jlive"].join("\r\n");
  f.streams[1]!.handlers.onData(encoder.encode(next), vi.fn());
  await advance();
  const buffer = f.term.buffer.active;
  const lines = Array.from({ length: buffer.length }, (_, i) => buffer.getLine(i)?.translateToString(true));
  expect(lines.filter(Boolean)).toEqual([...prefix, "live"]);
});
