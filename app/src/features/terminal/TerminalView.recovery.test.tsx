import { act, fireEvent, render, screen } from "@testing-library/react";
import { type ClientState, RpcError } from "../../rpc/client";
import type { ClientStream, StreamHandlers } from "../../rpc/client-streams";
import { useToasts } from "../../ui";
import { mock } from "./terminal-view-fixture";

// Use the renderer doubles with the real TerminalLink and its key bindings.
vi.doUnmock("./link");
const { TerminalView } = await import("./TerminalView");
const advance = (ms: number) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });

async function fixture(readOnly = false) {
  const streams: ClientStream[] = [];
  let connection!: (state: ClientState) => void;
  const client = {
    state: "ready" as ClientState,
    onState: (callback: (state: ClientState) => void) => {
      connection = callback;
      return () => {};
    },
    call: vi.fn().mockRejectedValue(new RpcError("internal")),
    openStream: vi.fn(async (_method: string, _params: unknown, handlers: StreamHandlers) => {
      // Numeric IDs may repeat after a new connection.
      const stream = { streamId: 7, end: vi.fn(() => handlers.onEnd()), write: vi.fn() };
      streams.push(stream);
      return stream;
    }),
  };
  mock.client = client;
  let deliver!: (text: string) => void;
  const readText = vi.fn(
    () =>
      new Promise<string>((resolve) => {
        deliver = resolve;
      }),
  );
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { readText } });
  const view = render(<TerminalView id="t1" readOnly={readOnly} />);
  await advance(0);
  const term = mock.terms.at(-1);
  const textarea = document.createElement("textarea");
  term.textarea = textarea;
  term.open.mock.calls[0][0].append(textarea);
  textarea.focus();
  term.paste.mockImplementation((text: string) => term.events.data(text));
  // xterm's native paste handler synchronously reads the event's clipboardData.
  textarea.addEventListener("paste", (event) => term.paste(event.clipboardData?.getData("text/plain")));
  const native = () => {
    const getData = vi.fn(() => "sample");
    fireEvent.paste(textarea, { clipboardData: { getData } });
    return getData;
  };
  const paste = async () => {
    term.events.key(new KeyboardEvent("keydown", { code: "KeyV", ctrlKey: true, shiftKey: true }));
    await advance(0);
  };
  const resize = async () => {
    term.events.resize({ cols: 123, rows: 31 });
    await advance(100);
  };
  const state = (next: ClientState) =>
    act(() => {
      client.state = next;
      connection(next);
    });
  return {
    view,
    term,
    textarea,
    native,
    paste,
    resize,
    client,
    streams,
    readText,
    state,
    deliver: () => deliver("sample\n"),
  };
}
beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  for (const item of useToasts.getState().items) useToasts.getState().dismiss(item.id);
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("a delayed clipboard read cannot cross a resize failure or consume a later input warning", async () => {
  const f = await fixture();
  await f.paste();
  expect(f.readText).toHaveBeenCalledOnce();
  await f.resize();
  expect(screen.getByRole("status")).toHaveTextContent("다시 연결 중 · 입력 전송 안 됨");
  await advance(100);
  expect(screen.queryByRole("status")).toBeNull();
  f.deliver();
  await advance(0);
  expect(f.term.paste).not.toHaveBeenCalled();
  expect(f.streams[1]!.write).not.toHaveBeenCalled();
  expect(useToasts.getState().items).toHaveLength(1);
  await f.resize();
  expect(screen.getByRole("status")).toHaveTextContent("연결 끊김 · 입력 전송 안 됨");
  f.term.events.data("lost");
  expect(useToasts.getState().items).toHaveLength(2);
  expect(f.streams[1]!.write).not.toHaveBeenCalled();
});
test("both paste paths skip clipboard access during recovery and work on a fresh live request", async () => {
  const f = await fixture();
  await f.resize();
  await f.paste();
  expect(f.readText).not.toHaveBeenCalled();
  expect(f.native()).not.toHaveBeenCalled();
  expect(useToasts.getState().items.length).toBeGreaterThan(0);
  await advance(100);
  expect(f.native()).toHaveBeenCalledOnce();
  await f.paste();
  f.deliver();
  await advance(0);
  expect(f.streams[0]!.write).not.toHaveBeenCalled();
  expect(f.streams[1]!.write).toHaveBeenCalledTimes(2);
});
test.each(["readonly", "blur", "hidden"])(
  "both paste paths reject an inactive target before reading (%s)",
  async (mode) => {
    const f = await fixture(mode === "readonly");
    if (mode === "blur") f.textarea.blur();
    if (mode === "hidden") vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    await f.paste();
    expect(f.readText).not.toHaveBeenCalled();
    expect(f.native()).not.toHaveBeenCalled();
  },
);
test("changing the focused input during a clipboard read cancels the paste", async () => {
  const f = await fixture();
  await f.paste();
  f.textarea.blur();
  f.deliver();
  await advance(0);
  expect(f.term.paste).not.toHaveBeenCalled();
  expect(useToasts.getState().items).toHaveLength(1);
});
test("replacing the view announces a pending paste once and never sends it to the replacement", async () => {
  const f = await fixture();
  await f.paste();
  f.view.rerender(<TerminalView id="t2" />);
  await advance(0);
  expect(useToasts.getState().items).toHaveLength(1);
  f.deliver();
  await advance(0);
  expect(useToasts.getState().items).toHaveLength(1);
  expect(f.term.paste).not.toHaveBeenCalled();
  expect(f.streams[1]!.write).not.toHaveBeenCalled();
});
test("an attach rejection supersedes its early onEnd and clears the retry message", async () => {
  const f = await fixture();
  f.state("reconnecting");
  expect(screen.getByRole("status")).toHaveTextContent("다시 연결 중 · 입력 전송 안 됨");
  f.client.openStream.mockImplementationOnce(async (_method, _params, handlers) => {
    handlers.onEnd();
    throw new RpcError("internal");
  });
  f.state("ready");
  expect(screen.getByRole("status")).toHaveTextContent("다시 연결 중 · 입력 전송 안 됨");
  await advance(0);
  expect(screen.getByRole("status")).toHaveTextContent("연결 끊김 · 입력 전송 안 됨");
  await advance(1000);
  expect(f.client.openStream).toHaveBeenCalledTimes(2);
});
