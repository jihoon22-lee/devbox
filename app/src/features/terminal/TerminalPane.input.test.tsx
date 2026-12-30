// Real xterm and TerminalLink under the panes: what each shell receives.
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { TooltipProvider, useToasts } from "../../ui";
import { openTarget } from "../../workbench/open";
import { resetWorkbench } from "../../workbench/store";
import { openShell, openShells, ShellScreen, shell } from "./test-shells";

const wire = vi.hoisted(() => ({
  client: {} as object,
  listed: (_ids: string[]) => {},
}));
vi.mock("../../rpc/RpcProvider", () => ({
  useRpc: () => wire.client,
  useRpcSession: () => ({ client: wire.client, state: "ready", generation: 0 }),
}));
vi.mock("./useSessions", async (importOriginal) => {
  const { create } = await import("zustand");
  const rows = (ids: string[], rev: string) => ({
    rev,
    items: ids.map((id) => ({ id, projectId: null, title: id, cwd: "/f", command: "bash", alive: true })),
  });
  const list = create(() => rows(["s1", "s2"], "1"));
  wire.listed = (ids) => list.setState(rows(ids, "2"), true);
  return {
    ...(await importOriginal<typeof import("./useSessions")>()),
    useSessionItems: () => list().items,
    useSessions: () => {
      const data = list();
      return { data, items: data.items, isError: false, isFetching: false, refetch: async () => {} };
    },
  };
});
vi.mock("@xterm/addon-webgl", () => ({}));
vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
const { Terminal } = await import("@xterm/xterm");

const advance = (ms = 1) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
const warnings = () => useToasts.getState().items.map((item) => item.title);
const received: Record<string, string[]> = {};
let attaches: string[] = [];
const ended: string[] = [];
/** A resize of this shell fails once, so its link attaches again. */
let lose: string | undefined;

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
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  window.history.replaceState({}, "", "/?renderer=dom");
  useToasts.setState({ items: [] });
  resetWorkbench();
  attaches = [];
  ended.length = 0;
  lose = undefined;
  for (const id of ["s1", "s2"]) received[id] = [];
  const streams: string[] = [];
  wire.client = {
    state: "ready",
    onState: () => () => {},
    subscribe: () => () => {},
    async call(method: string, params: { streamId: number }) {
      if (method !== "terminal.resize") return new Promise(() => {});
      if (streams[params.streamId] === lose) {
        lose = undefined;
        throw new Error("resize failed");
      }
    },
    async openStream(_method: string, { id }: { id: string }, handlers: { onOpened(result: object): void }) {
      attaches.push(id);
      const streamId = streams.push(id) - 1;
      handlers.onOpened({ streamId, cols: 80, rows: 24, extendedKeys: true });
      return {
        streamId,
        end: () => ended.push(id),
        write: (bytes: Uint8Array) => received[id]!.push(new TextDecoder().decode(bytes)),
      };
    },
  };
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

async function waitForTerminal() {
  await advance(2000);
  // The fake clock does not complete the import started by the first pane.
  await act(async () => {
    await import("./TerminalView");
  });
}

/** Two shells side by side, attached; the right one was opened last and has the keyboard. */
async function sideBySide() {
  const opened = vi.spyOn(Terminal.prototype, "open");
  openShell("s1");
  openShell("s2", "right", "s1");
  render(
    <QueryClientProvider client={new QueryClient()}>
      <TooltipProvider>
        <ShellScreen />
      </TooltipProvider>
    </QueryClientProvider>,
  );
  await waitForTerminal();
  const pane = (id: string) => document.querySelector<HTMLElement>(`[data-pane-target="terminal:${id}"]`)!;
  const area = (id: string) => pane(id).querySelector("textarea")!;
  const term = (id: string) =>
    opened.mock.contexts.find((item) => (item as InstanceType<typeof Terminal>).textarea === area(id)) as InstanceType<
      typeof Terminal
    >;
  expect(attaches).toEqual(["s1", "s2"]);
  const focus = async (id: string) => {
    act(() => area(id).focus());
    await advance();
    expect(area(id)).toHaveFocus();
  };
  return { pane, area, term, focus };
}
const type = (area: HTMLTextAreaElement, key: string) =>
  fireEvent.keyDown(area, { key, code: `Key${key.toUpperCase()}`, keyCode: key.toUpperCase().charCodeAt(0) });

test("returning to a shell starts at its last grid without keeping its stream or input alive", async () => {
  const opened = vi.spyOn(Terminal.prototype, "open");
  openShell("s1");
  render(
    <QueryClientProvider client={new QueryClient()}>
      <TooltipProvider>
        <ShellScreen />
      </TooltipProvider>
    </QueryClientProvider>,
  );
  await waitForTerminal();
  expect(attaches).toEqual(["s1"]);
  const select = async (id: string) => {
    act(() => void openTarget(shell(id)));
    await advance(2000);
  };
  const renderer = (index: number) => opened.mock.contexts[index] as InstanceType<typeof Terminal>;
  const first = renderer(0);
  const old = first.textarea!;
  act(() => first.resize(107, 39));
  await select("s2");
  expect(ended).toEqual(["s1"]);
  type(old, "x");
  type(document.activeElement as HTMLTextAreaElement, "y");
  act(() => renderer(1).resize(93, 26));
  await select("s1");
  expect(ended).toEqual(["s1", "s2"]);
  expect(attaches).toEqual(["s1", "s2", "s1"]);
  const returned = renderer(2);
  expect(returned.textarea).toHaveFocus();
  type(returned.textarea!, "z");
  expect(received).toEqual({ s1: ["z"], s2: ["y"] });
  // jsdom has no layout. Without the hint the new renderer starts at 80 × 24.
  expect([returned.cols, returned.rows]).toEqual([107, 39]);
});

test("a paste started in one shell reaches neither after the user went to the other and it attached again", async () => {
  let answer!: (text: string) => void;
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { readText: () => new Promise<string>((resolve) => (answer = resolve)) },
  });
  const f = await sideBySide();
  await f.focus("s1");
  fireEvent.keyDown(f.area("s1"), { key: "v", code: "KeyV", keyCode: 86, ctrlKey: true, shiftKey: true });
  await f.focus("s2");
  lose = "s1";
  act(() => f.term("s1").resize(88, 30));
  await advance(500);
  expect(attaches).toEqual(["s1", "s2", "s1"]);
  await act(async () => answer("pasted"));
  await advance();
  expect(received).toEqual({ s1: [], s2: [] });
  expect(warnings()).toEqual(["연결이나 입력 위치가 바뀌어 붙여넣지 않았습니다"]);
  type(f.area("s2"), "x");
  await advance();
  expect(received).toEqual({ s1: [], s2: ["x"] });
});

test("a syllable composed in one shell goes to it once when the user presses the other", async () => {
  const f = await sideBySide();
  await f.focus("s1");
  fireEvent.compositionStart(f.area("s1"));
  fireEvent.compositionUpdate(f.area("s1"), { data: "한" });
  f.area("s1").value += "한";
  await advance();
  // Chromium's order when the focus moves: the composition ends, then the textarea blurs.
  fireEvent.compositionEnd(f.area("s1"), { data: "한" });
  await f.focus("s2");
  expect(received).toEqual({ s1: ["한"], s2: [] });
  expect(warnings()).toEqual([]);
});

test("the shell that stays gets nothing typed after its neighbour ended by itself", async () => {
  const f = await sideBySide();
  await f.focus("s1");
  act(() => wire.listed(["s2"]));
  await advance();
  expect(openShells()).toEqual([["s2"]]);
  expect(f.pane("s2")).toHaveFocus();
  type(document.activeElement as HTMLTextAreaElement, "x");
  await advance();
  expect(received.s2).toEqual([]);
});
