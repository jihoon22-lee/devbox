// Register module mocks before loading the terminal view: the real xterm and TerminalLink under one client.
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
export function installTerminalClient(next: object) {
  client = next;
  return { Terminal, TerminalView };
}
export const advance = (ms = 1) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
export const warnings = () => useToasts.getState().items.map((item) => item.title);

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

export async function fixture(fin = false, readOnly = false, pair = false) {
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
      if (writes.length > (pair ? 2 : 1))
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
      {pair && <TerminalView id="t2" />}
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
  const otherArea = () => (opened.mock.contexts[1] as InstanceType<typeof Terminal>).textarea!;
  return { otherArea, area, term, writes, start, end, processKey, fail, recover, reconnect, view };
}
