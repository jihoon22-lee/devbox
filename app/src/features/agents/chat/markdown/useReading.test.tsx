import { cleanup, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { OpenedContext } from "../opened";
import { parser } from "./parser";
import { read } from "./read";
import { useReading } from "./useReading";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const head = ("paragraph\n\n```\n" + "x".repeat(6000) + "\n```\n\n").repeat(12);
const owner = new Map<string, unknown>();

function mount(text: string, opened = owner, open = true) {
  return renderHook(() => useReading(text, open, "4:answer"), {
    wrapper: ({ children }: { children: ReactNode }) => (
      <OpenedContext.Provider value={opened}>{children}</OpenedContext.Provider>
    ),
  });
}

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
