import { act, fireEvent, render, screen } from "@testing-library/react";
import { StrictMode } from "react";
import type { ClientState } from "../../rpc/client";
import type { StreamHandlers } from "../../rpc/client-streams";
import type { TerminalAttached } from "../../rpc/gen/rpc";
import { useToasts } from "../../ui";

let client: object;
vi.mock("../../rpc/RpcProvider", () => ({ useRpc: () => client }));
vi.mock("../../rpc/query", () => ({ useRpcQuery: () => ({}) }));
vi.mock("@xterm/addon-webgl", () => ({}));

// Use the real xterm DOM, timers, input handlers and TerminalLink.
vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
const { Terminal } = await import("@xterm/xterm");
const { TerminalView } = await import("./TerminalView");
const advance = (ms = 1) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
const warnings = () => useToasts.getState().items.map((item) => item.title);

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("matchMedia", () => ({
    addListener() {},
    removeListener() {},
    addEventListener() {},
    removeEventListener() {},
  }));
  class Observer {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  vi.stubGlobal("ResizeObserver", Observer);
  vi.stubGlobal("IntersectionObserver", Observer);
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  window.history.replaceState({}, "", "/?renderer=dom");
  for (const item of useToasts.getState().items) useToasts.getState().dismiss(item.id);
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

async function fixture(fin = false, readOnly = false) {
  const writes: string[][] = [];
  const opened = vi.spyOn(Terminal.prototype, "open");
  let connection!: (state: ClientState) => void;
  let close!: () => void;
  let resume!: () => void;
  client = {
    state: "ready",
    onState(callback: (state: ClientState) => void) {
      connection = callback;
      return () => {};
    },
    async call() {
      if (fin) close();
      throw new Error("resize failed");
    },
    async openStream(
      _method: string,
      _params: unknown,
      handlers: StreamHandlers & { onOpened(result: TerminalAttached): void },
    ) {
      close = handlers.onEnd;
      const sent: string[] = [];
      writes.push(sent);
      if (writes.length > 1)
        await new Promise<void>((resolve) => {
          resume = resolve;
        });
      handlers.onOpened({ streamId: 1, cols: 80, rows: 24, extendedKeys: true });
      // Reuse the numeric stream ID on purpose.
      return { streamId: 1, end: close, write: (bytes: Uint8Array) => sent.push(new TextDecoder().decode(bytes)) };
    },
  };
  const view = render(
    <StrictMode>
      <TerminalView id="t1" autoFocus readOnly={readOnly} />
    </StrictMode>,
  );
  await advance();
  const openedTerminal = opened.mock.contexts[0];
  if (!(openedTerminal instanceof Terminal)) throw new Error("Expected an opened terminal");
  const term = openedTerminal;
  const area = term.textarea!;
  expect(screen.queryByRole("status")).toBeNull();
  if (!readOnly) expect(area).toHaveFocus();
  function start(text = "입") {
    fireEvent.compositionStart(area);
    fireEvent.compositionUpdate(area, { data: text });
    area.value += text;
  }
  function end(text = "입") {
    fireEvent.compositionEnd(area, { data: text });
  }
  function processKey(text = "2") {
    fireEvent.keyDown(area, { keyCode: 229, key: "Process", code: "Digit2" });
    area.value += text;
  }
  async function fail() {
    term.resize(88, 30);
    await advance(200);
    expect(screen.getByRole("status")).toHaveTextContent("다시 연결 중");
    expect(writes).toHaveLength(2);
  }
  async function recover() {
    await act(async () => {
      resume();
    });
    expect(screen.queryByRole("status")).toBeNull();
  }
  async function reconnect() {
    act(() => {
      connection("reconnecting");
      connection("ready");
    });
    await recover();
  }
  return { area, term, writes, start, end, processKey, fail, recover, reconnect, view };
}

describe.each([false, true])("resize rejection (early FIN %s)", (fin) => {
  test.each(["before resize", "during recovery", "pending end", "pending 229"])(
    "does not send IME input from another attachment (%s)",
    async (mode) => {
      const f = await fixture(fin);
      if (mode === "before resize") f.start();
      await f.fail();
      if (mode === "pending 229") f.processKey();
      else {
        if (mode !== "before resize") f.start();
        await advance();
        if (mode === "pending end") f.end();
      }
      await f.recover();
      if (mode === "before resize" || mode === "during recovery") f.end();
      await advance();
      expect(f.writes).toEqual([[], []]);
      expect(warnings()).toEqual(["연결이 끊겨 입력을 보내지 못했습니다"]);
      f.start("새");
      await advance();
      f.end("새");
      await advance();
      f.processKey();
      await advance();
      expect(f.writes[1]).toEqual(["새", "2"]);
    },
  );
});
test.each(["end", "229"])(
  "replacing the transport before xterm's %s timer runs cannot reuse its input",
  async (mode) => {
    const f = await fixture();
    if (mode === "229") f.processKey();
    else {
      f.start();
      await advance();
      f.end();
    }
    await f.reconnect();
    await advance();
    expect(f.writes).toEqual([[], []]);
    expect(warnings()).toHaveLength(1);
  },
);
test("healthy compositions, immediate Enter, cancellation and ordinary keys keep their order", async () => {
  const f = await fixture();
  f.start("한");
  await advance();
  f.end("한");
  f.start("글");
  await advance();
  f.end("글");
  fireEvent.keyDown(f.area, { key: "Enter", code: "Enter", keyCode: 13 });
  await advance();
  f.start("");
  f.end("");
  await advance();
  f.processKey();
  await advance();
  fireEvent.keyDown(f.area, { key: "a", code: "KeyA", keyCode: 65 });
  await advance();
  expect(f.writes).toEqual([["한", "글", "\r", "2", "a"]]);
  expect(warnings()).toEqual([]);
});
test.each(["active", "pending"])(
  "Enter finishing a stale %s composition cannot run on the replacement",
  async (mode) => {
    const f = await fixture();
    await f.fail();
    f.start();
    await advance();
    if (mode === "pending") f.end();
    await f.recover();
    fireEvent.keyDown(f.area, { key: "Enter", code: "Enter", keyCode: 13 });
    await advance();
    fireEvent.keyDown(f.area, { key: "a", code: "KeyA", keyCode: 65 });
    fireEvent.keyDown(f.area, { key: "Enter", code: "Enter", keyCode: 13 });
    expect(f.writes).toEqual([[], ["a", "\r"]]);
    expect(warnings()).toHaveLength(1);
  },
);
test.each(["composition", "229"])("a fresh %s arriving before the stale commit timer survives", async (mode) => {
  const f = await fixture();
  await f.fail();
  f.start();
  await advance();
  f.end();
  await f.recover();
  if (mode === "composition") {
    f.start("후");
    f.end("후");
  } else f.processKey();
  await advance();
  expect(f.writes).toEqual([[], [mode === "composition" ? "후" : "2"]]);
  expect(warnings()).toHaveLength(1);
});
test("direct data, terminal replies and paste are independent of the stale composition", async () => {
  const f = await fixture();
  await f.fail();
  f.start();
  await advance();
  await f.recover();
  f.term.write("\x1b[5n");
  await advance();
  f.term.input("x");
  f.end();
  f.term.input("y");
  await advance();
  f.term.paste("abc");
  expect(f.writes).toEqual([[], ["\x1b[0n", "x", "y", "abc"]]);
  expect(warnings()).toHaveLength(1);
});
test("cancelling an empty stale composition neither warns nor drops the next key", async () => {
  const f = await fixture();
  await f.fail();
  f.start();
  await advance();
  await f.recover();
  f.area.value = "";
  f.end("");
  await advance();
  fireEvent.keyDown(f.area, { key: "a", code: "KeyA", keyCode: 65 });
  expect(f.writes).toEqual([[], ["a"]]);
  expect(warnings()).toEqual([]);
});
test("read-only views never write or warn about input", async () => {
  const f = await fixture(false, true);
  f.start();
  await advance();
  f.end();
  await advance();
  f.processKey();
  await advance();
  expect(f.writes).toEqual([[]]);
  expect(warnings()).toEqual([]);
});
test.each([false, true])("a late DOM commit after stale Enter cannot regain ownership (shift %s)", async (shiftKey) => {
  const f = await fixture();
  await f.fail();
  f.start();
  await advance();
  await f.recover();
  fireEvent.keyDown(f.area, { key: "Enter", code: "Enter", keyCode: 13, shiftKey });
  f.area.value = "입";
  f.end();
  await advance();
  fireEvent.keyDown(f.area, { key: "Enter", code: "Enter", keyCode: 13, shiftKey: true });
  expect(f.writes).toEqual([[], ["\x1b[13;2u"]]);
  expect(warnings()).toHaveLength(1);
});
test("a fresh key that flushes stale text is sent, and a subsequent failure warns separately", async () => {
  const f = await fixture();
  await f.fail();
  f.start();
  await advance();
  f.end();
  await f.recover();
  fireEvent.keyDown(f.area, { key: "a", code: "KeyA", keyCode: 65 });
  await advance();
  f.term.resize(90, 30);
  await advance(100);
  f.term.input("x");
  f.term.input("y");
  expect(f.writes).toEqual([[], ["a"]]);
  expect(warnings()).toHaveLength(2);
});
const UNSENT = "조합 중인 글자를 보내지 못했습니다. 입력 내용을 다시 확인해 주세요";
test("unmount removes the old listeners even if a commit is queued", async () => {
  const f = await fixture();
  f.start();
  await advance();
  f.end();
  f.view.unmount();
  await advance();
  expect(f.writes).toEqual([[]]);
  expect(document.body.contains(f.area)).toBe(false);
  expect(warnings()).toEqual([UNSENT]);
});
test.each(["composing", "queued"])(
  "unmount reports %s text that xterm's blur already cleared from the textarea",
  async (mode) => {
    const f = await fixture();
    f.start();
    await advance();
    if (mode === "queued") f.end();
    // Chromium blurs a focused element that is removed, before the view's cleanup runs.
    f.area.blur();
    expect(f.area.value).toBe("");
    f.view.unmount();
    await advance();
    expect(f.writes).toEqual([[]]);
    expect(warnings()).toEqual([UNSENT]);
  },
);
test("unmount stays quiet after a composition that ended empty", async () => {
  const f = await fixture();
  f.start("");
  f.end("");
  f.view.unmount();
  await advance();
  expect(f.writes).toEqual([[]]);
  expect(warnings()).toEqual([]);
});
test("an immediate Enter after empty cancellation still belongs to the live connection", async () => {
  const f = await fixture();
  await f.fail();
  f.start();
  await advance();
  await f.recover();
  f.area.value = "";
  f.end("");
  fireEvent.keyDown(f.area, { key: "Enter", code: "Enter", keyCode: 13 });
  await advance();
  expect(f.writes).toEqual([[], ["\r"]]);
  expect(warnings()).toEqual([]);
});

test.each(["letters", "229", "composition"])(
  "rapid Enter cannot send a discarded %s prefix or execute an uncertain line",
  async (mode) => {
    const f = await fixture();
    await f.fail();
    if (mode === "letters") {
      for (const key of "abc") {
        fireEvent.keyDown(f.area, { key, code: "Key" + key.toUpperCase(), keyCode: key.toUpperCase().charCodeAt(0) });
        // Screen-reader mode allows the browser to echo keys into xterm's textarea.
        f.area.value += key;
      }
    } else if (mode === "229") f.processKey();
    else {
      f.start();
      f.end();
    }
    await advance();
    await f.recover();
    expect(f.area.value).toBe("");
    f.start("새");
    f.end("새");
    fireEvent.keyDown(f.area, { key: "Enter", code: "Enter", keyCode: 13 });
    await advance();
    // xterm's compositionupdate timer may still have the previous end offset.
    expect([[], ["새", "\r"]]).toContainEqual(f.writes[1]);
    expect(warnings()).toHaveLength(1);
    f.start("후");
    await advance();
    f.end("후");
    fireEvent.keyDown(f.area, { key: "Enter", code: "Enter", keyCode: 13 });
    expect(f.writes[1]?.slice(-2)).toEqual(["후", "\r"]);
  },
);
test.each(["immediate", "active", "paste", "enter"])(
  "standalone 229 cannot steal a fresh %s action or lose the warning",
  async (mode) => {
    const f = await fixture();
    await f.fail();
    f.processKey();
    await f.recover();
    if (mode === "paste") f.term.paste("v");
    else if (mode === "enter") fireEvent.keyDown(f.area, { key: "Enter", code: "Enter", keyCode: 13 });
    else {
      f.start("새");
      if (mode === "active") await advance();
      f.end("새");
    }
    f.term.input("x");
    await advance();
    const sent = f.writes[1]?.join("");
    if (mode === "enter") expect(sent).toBe("x");
    else if (mode === "paste") expect(sent).toBe("vx");
    else expect(sent).toBe("x새");
    expect(warnings()).toHaveLength(1);
  },
);
test.each(["key", "direct", "paste"])(
  "a fresh %s timer interleaved with a stale commit remains independent",
  async (mode) => {
    const f = await fixture();
    await f.fail();
    f.start();
    await advance();
    f.area.addEventListener(
      "compositionend",
      () =>
        setTimeout(() => {
          if (mode === "key") fireEvent.keyDown(f.area, { key: "a", code: "KeyA", keyCode: 65 });
          else if (mode === "direct") f.term.input("a");
          else f.term.paste("a");
        }, 0),
      { capture: true, once: true },
    );
    f.end();
    await f.recover();
    await advance();
    expect(f.writes).toEqual([[], ["a"]]);
    expect(warnings()).toHaveLength(1);
  },
);
test("rapid independent 229s followed by a new commit do not send the new text twice", async () => {
  const f = await fixture();
  await f.fail();
  f.processKey();
  await f.recover();
  f.processKey("3");
  f.start("새");
  f.end("새");
  await advance();
  expect(f.writes[1]?.join("")).toBe("3새");
  expect(warnings()).toHaveLength(1);
});
test.each(["key", "direct", "paste"])(
  "a fresh %s equal to an expired 229 still belongs to the new connection",
  async (mode) => {
    const f = await fixture();
    await f.fail();
    f.area.parentElement!.addEventListener(
      "keydown",
      () =>
        setTimeout(() => {
          if (mode === "key") fireEvent.keyDown(f.area, { key: "2", code: "Digit2", keyCode: 50 });
          else if (mode === "direct") f.term.input("2");
          else f.term.paste("2");
        }, 0),
      { capture: true, once: true },
    );
    f.processKey();
    await f.recover();
    await advance();
    expect(f.writes).toEqual([[], ["2"]]);
    expect(warnings()).toHaveLength(1);
  },
);
test("synthetic input text cannot replace the data of an uncertain immediate Enter", async () => {
  const f = await fixture();
  await f.fail();
  f.processKey();
  await advance();
  await f.recover();
  f.start("새");
  fireEvent.input(f.area, { inputType: "insertCompositionText", data: "새", isComposing: true });
  f.end("새");
  fireEvent.keyDown(f.area, { key: "Enter", code: "Enter", keyCode: 13 });
  await advance();
  expect(f.writes).toEqual([[], []]);
  expect(warnings()).toHaveLength(1);
});
test.each(["digits", "revised"])(
  "overlapping unresolved fresh IME events after %s cannot submit a partial line",
  async (mode) => {
    const f = await fixture();
    await f.fail();
    if (mode === "digits") {
      f.processKey();
      f.processKey();
    } else {
      f.start();
      await advance();
      fireEvent.compositionUpdate(f.area, { data: "입력" });
      f.area.value = "입력";
      f.end("입력");
      await advance();
    }
    await f.recover();
    f.processKey("3");
    f.start("새");
    f.end("새");
    fireEvent.keyDown(f.area, { key: "Enter", code: "Enter", keyCode: 13 });
    await advance();
    fireEvent.keyDown(f.area, { key: "a", code: "KeyA", keyCode: 65 });
    expect(f.writes).toEqual([[], ["a"]]);
    expect(warnings()).toHaveLength(1);
  },
);
test("a late compositionend cannot duplicate a fresh composition flushed by Enter", async () => {
  const f = await fixture();
  await f.fail();
  f.processKey();
  await advance();
  await f.recover();
  f.start("새");
  await advance();
  fireEvent.keyDown(f.area, { key: "Enter", code: "Enter", keyCode: 13 });
  f.area.value = "새";
  f.end("새");
  await advance();
  expect(f.writes).toEqual([[], ["새", "\r"]]);
  expect(warnings()).toHaveLength(1);
});
test.each([false, true])(
  "a fast second syllable cannot submit only the first one (recovered %s)",
  async (recovered) => {
    const f = await fixture();
    if (recovered) {
      await f.fail();
      await f.recover();
    }
    const target = f.writes.at(-1)!;
    const enter = () => fireEvent.keyDown(f.area, { key: "Enter", code: "Enter", keyCode: 13 });
    f.start("한");
    await advance();
    f.end("한");
    await advance();
    f.start("글");
    if (recovered) f.end("글");
    enter();
    if (!recovered) f.end("글");
    await advance();
    expect(target).toEqual(["한"]);
    expect(warnings()).toEqual(["조합 중인 글자를 보내지 못했습니다. 입력 내용을 다시 확인해 주세요"]);
    f.start("글");
    await advance();
    f.end("글");
    enter();
    await advance();
    expect(target).toEqual(["한", "글", "\r"]);
    f.start("한글");
    f.end("한글");
    enter();
    await advance();
    expect(warnings()).toHaveLength(2);
  },
);
test.each([
  { key: "m", data: "\r" },
  { key: "j", data: "\n" },
  { key: "c", data: "\x03" },
])("Ctrl+$key cannot submit a stale line and remains usable on live input", async ({ key, data }) => {
  const f = await fixture();
  const chord = () =>
    fireEvent.keyDown(f.area, {
      key,
      code: "Key" + key.toUpperCase(),
      keyCode: key.toUpperCase().charCodeAt(0),
      ctrlKey: true,
    });
  await f.fail();
  f.start();
  await advance();
  await f.recover();
  chord();
  f.end();
  await advance();
  const allowed = key === "c" ? [data] : [];
  expect(f.writes[1]).toEqual(allowed);
  expect(warnings()).toEqual(["연결이 끊겨 입력을 보내지 못했습니다"]);
  f.start("새");
  await advance();
  f.end("새");
  chord();
  await advance();
  f.start("");
  f.end("");
  await advance();
  chord();
  expect(f.writes[1]).toEqual([...allowed, "새", data, data]);
  expect(warnings()).toHaveLength(1);
});
