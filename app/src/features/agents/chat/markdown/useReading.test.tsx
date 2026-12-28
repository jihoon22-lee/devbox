import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { OpenedContext } from "../opened";
import * as own from "./own";
import { parser } from "./parser";
import { read } from "./read";
import { useReading } from "./useReading";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const head = ("paragraph\n\n```\n" + "x".repeat(6000) + "\n```\n\n").repeat(12);
const owner = new Map<string, unknown>();

it("checks the committed prefix once per append and starts over on replacement or truncation", () => {
  const view = renderHook((text) => useReading(text, true, "prefix"), { initialProps: head });
  const first = view.result.current!.chunks[0];
  const check = vi.spyOn(own, "hasPrefix");
  const appended = head + "끝🙂";
  view.rerender(appended);
  expect(view.result.current!.chunks[0]).toBe(first);
  expect(check.mock.calls.filter(([text, before]) => text === appended && before === head).length).toBe(1);

  const replaced = appended.replace("xxx", "xyz") + " 추가";
  view.rerender(replaced);
  const changed = view.result.current!;
  expect(changed.chunks[0]).not.toBe(first);
  expect(changed.blocks[1]).toMatchObject({ code: expect.stringContaining("xyz") });
  view.rerender(replaced.slice(0, head.length));
  expect(view.result.current!.chunks[0]).not.toBe(changed.chunks[0]);
  expect(view.result.current!.blocks.at(-1)).toMatchObject({ kind: "code", closed: true });
});

it("checks each slow target once against the mounted answer across slices and restarts", () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  let clock = 0;
  vi.spyOn(performance, "now").mockImplementation(() => (clock += 10));
  const view = renderHook((text) => useReading(text, true, "slices"), { initialProps: head });
  const mounted = view.result.current!;
  const check = vi.spyOn(own, "hasPrefix");
  const first = head + "~~~\n" + "a\n".repeat(9000);
  view.rerender(first);
  expect(view.result.current).toBe(mounted);
  act(() => {
    vi.advanceTimersToNextTimer();
  });
  const replaced = first.replace("xxx", "xyz");
  view.rerender(replaced);
  expect(view.result.current).toBeUndefined();
  act(() => {
    vi.advanceTimersToNextTimer();
  });
  const last = head + "~~~\n" + "b\n".repeat(9000);
  view.rerender(last);
  expect(view.result.current).toBe(mounted);
  act(() => {
    vi.runAllTimers();
  });
  expect(view.result.current!.chunks[0]).toBe(mounted.chunks[0]);
  expect(view.result.current!.blocks.at(-1)).toMatchObject({ code: "b\n".repeat(8999) + "b" });
  for (const target of [first, replaced, last]) {
    expect(check.mock.calls.filter(([text, before]) => text === target && before === head).length).toBe(1);
  }
});

it("does not recheck the pending append on unrelated renders between slices", () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  let clock = 0;
  vi.spyOn(performance, "now").mockImplementation(() => (clock += 10));
  const view = renderHook((text) => useReading(text, true, "repeated"), { initialProps: head });
  const check = vi.spyOn(own, "hasPrefix");
  const first = head + "~~~\n" + "a\n".repeat(9000);
  const next = first + "끝\n~~~";
  view.rerender(first);
  for (let i = 0; i < 3; i++) {
    view.rerender(next);
    act(() => {
      vi.advanceTimersToNextTimer();
    });
  }
  for (const base of [head, first])
    expect(check.mock.calls.filter(([text, before]) => text === next && before === base)).toHaveLength(1);
  act(() => {
    vi.runAllTimers();
  });
  expect(view.result.current!.text === next).toBe(true);
});

it("starts the next slow append from the finished slice while keeping the older mounted answer", () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const view = renderHook((text) => useReading(text, true, "catch-up"), { initialProps: head });
  const mounted = view.result.current!;
  const check = vi.spyOn(own, "hasPrefix");
  const first = head + "~~~\n" + "a\n".repeat(9000);
  const last = first + "b\n".repeat(9000) + "~~~\n\n끝";
  view.rerender(first);
  view.rerender(last);
  act(() => {
    vi.runAllTimers();
  });
  expect(view.result.current).toBe(mounted);
  check.mockClear();
  view.rerender(last);
  view.rerender(last);
  expect(check.mock.calls.filter(([text, before]) => text === last && before === head)).toHaveLength(0);
  act(() => {
    vi.runAllTimers();
  });
  expect(view.result.current!.text === last).toBe(true);
  expect(view.result.current!.chunks[0]).toBe(mounted.chunks[0]);
  expect(view.result.current!.blocks.at(-1)).toMatchObject({ text: "끝" });
});

function mount(text: string, opened = owner, open = true) {
  return renderHook(() => useReading(text, open, "4:answer"), {
    wrapper: ({ children }: { children: ReactNode }) => (
      <OpenedContext.Provider value={opened}>{children}</OpenedContext.Provider>
    ),
  });
}

it("resumes a dense list below 64 KiB from the same four-entry cache", async () => {
  const text = "- x\n".repeat(12000);
  const task = new Map<string, unknown>();
  const first = mount(text, task, false);
  await waitFor(() => expect(!!first.result.current).toBe(true), { timeout: 10_000 });
  const saved = first.result.current;
  first.unmount();
  const next = mount(text, task, false);
  expect(next.result.current === saved).toBe(true);
  next.unmount();
  for (let n = 0; n < 4; n++) mount(head, new Map()).unmount();
  expect(mount(text, task, false).result.current === undefined).toBe(true);
});

it("resumes the same open answer after a tab switch without parsing its head again", () => {
  const first = mount(head);
  const block = first.result.current!.blocks[0];
  first.unmount();
  const parse = vi.spyOn(parser, "startParse");
  const same = mount(head);
  expect(parse).not.toHaveBeenCalled();
  same.unmount();
  for (let n = 1; n <= 10; n++) {
    const text = head + "**last" + "a".repeat(n);
    parse.mockClear();
    const next = mount(text);
    expect(parse).toHaveBeenCalledTimes(1);
    expect(next.result.current!.blocks[0]).toBe(block);
    expect(next.result.current!.blocks.at(-1)).toMatchObject({ text: expect.stringContaining("last" + "a".repeat(n)) });
    next.unmount();
  }
  const ended = mount(head + "**lastaaaaaaaaaa", owner, false);
  expect(ended.result.current!.blocks.at(-1)).toMatchObject({ text: expect.stringMatching(/lastaaaaaaaaaa$/) });
});

it("does not reuse a replacement, another task or an evicted answer", () => {
  const first = mount(head);
  const block = first.result.current!.blocks[0];
  first.unmount();
  for (let index = 0; index < 4; index++) {
    const other = mount(head, new Map());
    expect(other.result.current!.blocks[0]).not.toBe(block);
    other.unmount();
  }
  expect(mount(head).result.current!.blocks[0]).not.toBe(block);
  expect(mount("replacement").result.current!.blocks).toMatchObject([{ text: "replacement" }]);
});

it("yields while first reading a large open answer and catches up with its closing text", async () => {
  const text = "x".repeat(300_000);
  const view = renderHook(({ text, open }) => useReading(text, open, "5:answer"), {
    initialProps: { text, open: true },
  });
  expect(view.result.current === undefined).toBe(true);
  view.rerender({ text: text + "\n\n**end", open: false });
  await waitFor(() => expect(view.result.current?.blocks.length).toBeTruthy(), { timeout: 10000 });
  const expected = read(text + "\n\n**end", false);
  expect(view.result.current?.blocks.map((b) => b.key)).toEqual(expected.blocks.map((b) => b.key));
  expect(view.result.current?.blocks.at(-1)).toMatchObject({ text: expect.stringMatching(/end$/) });
});

it("yields before the first parse of many short mixed blocks and resumes the completed answer immediately", async () => {
  const text =
    "## Title\n\nSome words of a paragraph.\n\n- one\n- two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n~~~\nlet x = 1;\n~~~\n\n".repeat(
      800,
    );
  const task = new Map<string, unknown>();
  const view = renderHook(({ text, open }) => useReading(text, open, "4:answer"), {
    initialProps: { text, open: true },
    wrapper: ({ children }: { children: ReactNode }) => (
      <OpenedContext.Provider value={task}>{children}</OpenedContext.Provider>
    ),
  });
  expect(view.result.current === undefined).toBe(true);
  const finished = text + "**마지막";
  view.rerender({ text: finished, open: false });
  await waitFor(() => expect(view.result.current?.text === finished).toBe(true), { timeout: 10000 });
  const reading = view.result.current!;
  expect(reading.blocks.at(-1)).toMatchObject({ text: "**마지막" });
  view.unmount();
  expect(mount(finished, task, false).result.current === reading).toBe(true);
});

it("does not finish a superseded slow read before starting the replacement", async () => {
  const parse = vi.spyOn(parser, "startParse");
  const view = renderHook((text) => useReading(text, true, "6:answer"), {
    initialProps: "superseded\n\n~~~\n" + "a".repeat(300_000),
  });
  const replacement = "only the new answer\n\n~~~\n" + "b".repeat(300_000);
  view.rerender(replacement);
  await waitFor(() => expect(view.result.current?.text === replacement).toBe(true), { timeout: 10000 });
  expect(parse.mock.calls.some(([input]) => String(input).startsWith("superseded"))).toBe(false);
});

it("returns a completed answer without parsing it again or hiding its unfinished marks", () => {
  const task = new Map<string, unknown>();
  const text = head + "**last";
  const first = mount(text, task, false);
  const complete = first.result.current;
  expect(complete?.blocks.at(-1)).toMatchObject({ text: "**last" });
  first.unmount();
  const parse = vi.spyOn(parser, "startParse");
  const again = mount(text, task, false);
  expect(parse).not.toHaveBeenCalled();
  expect(again.result.current === complete).toBe(true);
  again.unmount();
  // A fresh open stream at that position is still read with the normal hold-back rules.
  const open = mount(text, task, true);
  expect(open.result.current?.blocks.at(-1)).toMatchObject({ text: "**last**" });
});

it("does not scan a long prefix with startsWith while still rejecting a changed middle", () => {
  const task = new Map<string, unknown>();
  const prefix = head + "끝🙂";
  const first = mount(prefix, task);
  const block = first.result.current!.blocks[0];
  first.unmount();
  const check = vi.spyOn(String.prototype, "startsWith");
  const next = mount(prefix + " 새 글", task);
  const scans = check.mock.calls.filter(([search]) => search === prefix).length;
  check.mockRestore();
  expect(scans).toBe(0);
  expect(next.result.current!.blocks[0]).toBe(block);
  next.unmount();
  const changed = prefix.replace("xxx", "xyz") + " 새 글 추가";
  const replaced = mount(changed, task);
  expect(replaced.result.current!.blocks[0]).not.toBe(block);
  expect(replaced.result.current!.blocks[1]).toMatchObject({ code: expect.stringContaining("xyz") });
});
