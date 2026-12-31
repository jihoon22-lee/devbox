import { act, cleanup, renderHook } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useDocuments } from "../documents/store";
import { holdNote, NotesWire } from "./test-wire";
import { useRendering } from "./useRendering";

const path = "dir/a.md";
const source = "![그림](a.png)\n" + "가".repeat(16 * 1024);
const check = "notes.images_current";
const render = "notes.render";
const original = { html: "<p>처음</p>", mermaid: ["graph LR; A-->B"], imageToken: "one" };
let wire: NotesWire;
beforeEach(() => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  wire = new NotesWire();
  wire.handlers[render] = () => original;
  wire.handlers[check] = () => ({ current: true });
});
afterEach(() => {
  cleanup();
  useDocuments.setState({ docs: {} });
  vi.useRealTimers();
});

async function settle(ms = 0) {
  await act(async () => vi.advanceTimersByTimeAsync(ms));
}

async function open(text = source, now = true) {
  holdNote(path, text);
  const view = renderHook(({ on, at }) => useRendering(at, at, { now, on }), {
    initialProps: { on: true, at: path },
    wrapper: ({ children }: { children: ReactNode }) => <RpcProvider client={wire.client}>{children}</RpcProvider>,
  });
  await settle();
  if (!now) await settle(250);
  const reopen = async () => {
    view.rerender({ on: false, at: path });
    view.rerender({ on: true, at: path });
    await settle(250);
  };
  return { ...view, reopen };
}

test("an expired image token is replaced even for the same HTML without replacing the drawing", async () => {
  const view = await open();
  const previous = view.result.current.drawing;
  expect(previous?.rendered.html).toBe(original.html);
  wire.handlers[check] = () => ({ current: false });
  wire.handlers[render] = () => ({ ...original, imageToken: "two" });
  await view.reopen();
  expect(view.result.current.drawing).toBe(previous);
  wire.handlers[check] = () => ({ current: true });
  await view.reopen();
  expect(wire.requests(check)).toEqual([
    { path, token: "one" },
    { path, token: "two" },
  ]);
  expect(view.result.current.drawing).toBe(previous);
  expect(wire.requests(render)).toHaveLength(2);
});

test.each(["changed", "missing", "unknown"])(
  "the picture response uses the actual buffer for a fresh drawing (%s)",
  async (cause) => {
    const view = await open();
    wire.handlers[check] = () => {
      if (cause === "unknown") throw new RpcError("method_not_found");
      return { current: false };
    };
    const next = { html: "<p>다른 그림</p>", mermaid: [], imageToken: cause === "missing" ? undefined : "new" };
    wire.handlers[render] = () => next;
    await view.reopen();
    expect(wire.requests(check)).toEqual([{ path, token: "one" }]);
    expect(wire.requests(render)[1]).toMatchObject({ path, text: source });
    expect(view.result.current.drawing?.rendered.html).toBe(next.html);
    if (cause === "missing") {
      await view.reopen();
      expect(wire.requests(check)).toHaveLength(1);
      expect(wire.requests(render)).toHaveLength(3);
    }
  },
);

test("a legacy renderer receives one plain read after rejecting opt-in", async () => {
  wire.handlers[render] = ({ checkImages }) => {
    if (checkImages) throw new RpcError("invalid_params");
    return { html: original.html, mermaid: [] };
  };
  const view = await open();
  expect(wire.requests(render)).toEqual([
    { path, text: source, checkImages: true },
    { path, text: source },
  ]);
  expect(view.result.current.drawing?.rendered.html).toBe(original.html);
  expect(view.result.current.error).toBeUndefined();
  await view.reopen();
  expect(wire.requests(render).slice(2)).toEqual([{ path, text: source }]);
  expect(wire.requests(check)).toHaveLength(0);
});

test("a delayed rejection cannot send the previous text again after an edit", async () => {
  let rejectFirst!: () => void;
  wire.handlers[render] = () =>
    new Promise((_, reject) => {
      rejectFirst = () => reject(new RpcError("invalid_params"));
    });
  const view = await open();
  expect(wire.requests(render)).toHaveLength(1);
  const changed = source + " new";
  act(() => holdNote(path, changed));
  wire.handlers[render] = () => original;
  await act(async () => rejectFirst());
  await settle(250);
  expect(wire.requests(render).slice(1)).toEqual([{ path, text: changed, checkImages: true }]);
  expect(view.result.current.drawing?.text).toBe(changed);
});

test("a late full response cannot install an expired token over a newer edit", async () => {
  const view = await open();
  wire.handlers[check] = () => ({ current: false });
  let resume!: () => void;
  wire.handlers[render] = () =>
    new Promise((resolve) => {
      resume = () => resolve({ ...original, imageToken: "outdated" });
    });
  await view.reopen();
  expect(wire.requests(render)).toHaveLength(2);
  const changed = source + " new";
  act(() => holdNote(path, changed));
  wire.handlers[render] = () => ({ ...original, imageToken: "latest" });
  await act(async () => resume());
  await settle(250);
  expect(view.result.current.drawing?.text).toBe(changed);
  wire.handlers[check] = () => ({ current: true });
  await view.reopen();
  expect(wire.requests(check)).toEqual([
    { path, token: "one" },
    { path, token: "latest" },
  ]);
});

test("an errored picture check can be retried without losing the last drawing", async () => {
  const view = await open();
  const before = view.result.current.drawing;
  wire.handlers[check] = () => {
    throw new RpcError("internal");
  };
  await view.reopen();
  expect(view.result.current.error).toBeTruthy();
  expect(wire.requests(render)).toHaveLength(1);
  wire.handlers[check] = () => ({ current: true });
  await act(async () => view.result.current.again());
  expect(view.result.current.error).toBeUndefined();
  expect(view.result.current.drawing).toBe(before);
  expect(wire.requests(check)).toHaveLength(2);
});

test.each(["off", "edit", "move", "reconnect", "batched reconnect"])(
  "a late check cannot ask for an obsolete rendering after %s",
  async (cause) => {
    let resume!: () => void;
    wire.handlers[check] = () =>
      new Promise((resolve) => {
        resume = () => resolve({ current: false });
      });
    const view = await open();
    await view.reopen();
    expect(wire.requests(check)).toHaveLength(1);
    const other = "other/moved.md";
    if (cause === "off") view.rerender({ on: false, at: path });
    if (cause === "edit") act(() => holdNote(path, source + "!"));
    if (cause === "move") {
      act(() => holdNote(other, source));
      view.rerender({ on: true, at: other });
    }
    if (cause === "reconnect") {
      await act(async () => wire.close());
      await act(async () => wire.connect());
    }
    if (cause === "batched reconnect") {
      await act(async () => {
        wire.close();
        wire.connect();
      });
      expect(wire.client.welcomeCount).toBe(2);
    }
    await act(async () => resume());
    await settle(250);
    const expected =
      cause === "off"
        ? []
        : [
            {
              path: cause === "move" ? other : path,
              text: cause === "edit" ? source + "!" : source,
              checkImages: true,
            },
          ];
    expect(wire.requests(render).slice(1)).toEqual(expected);
    expect(wire.requests(check)).toHaveLength(1);
  },
);

test.each(["small", "preview", "plain"])("%s reads keep the existing query shape", async (kind) => {
  const text = kind === "small" ? "![그림](a.png)" : kind === "plain" ? "A".repeat(50_000) : source;
  const view = await open(text, kind !== "preview");
  expect(view.result.current.drawing).toBeDefined();
  expect(wire.requests(render)).toEqual([{ path, text }]);
});
