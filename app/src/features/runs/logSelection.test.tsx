import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { streamFrame } from "../../rpc/frame";
import type { LogLine, LogSource, QuoteLogs } from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useToasts } from "../../ui";
import { SendToNote } from "../notes/SendToNoteDialog";
import { useSendToNote } from "../notes/sendToNote";
import { ProjectWire } from "../projects/test-wire";
import { registerTransformsNavigation, useTransformHandoff } from "../tools/transforms/handoff";
import { LogView } from "./LogView";
import { useLogSelection } from "./logSelection";
import type { LogRow } from "./logState";
import { sourceKey } from "./model";

const source: LogSource = { kind: "file", path: "/owned/app.log" };

beforeEach(() => {
  vi.restoreAllMocks();
  useToasts.setState({ items: [] });
  registerTransformsNavigation(() => {});
  window.getSelection()?.removeAllRanges();
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(320);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(900);
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(320);
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(900);
  Object.defineProperty(HTMLElement.prototype, "scrollTo", { configurable: true, value: vi.fn() });
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    const virtual = this.hasAttribute("data-source") ? (this.parentElement as HTMLElement) : null;
    const list = this.closest('[role="log"]');
    const top =
      virtual && list ? Number(/translateY\((\d+)px\)/.exec(virtual.style.transform)?.[1]) - list.scrollTop : 0;
    const height = virtual ? 24 : this === list ? 320 : 0;
    return { top, bottom: top + height, left: 0, right: 900, width: 900, height, x: 0, y: top } as DOMRect;
  });
});
/** The middle of the nth row from the top of the list. */
const at = (n: number) => ({ x: 100, y: n * 24 + 12 });

type Fed = { src?: LogSource; text: string };
function deliver(wire: ProjectWire, lines: Fed[]) {
  const text = lines
    .map(({ src = source, text }) => JSON.stringify({ src, ts: "2026-12-24T01:02:03.456Z", stream: "stdout", text }))
    .join("\n");
  const bytes = new TextEncoder().encode(`${text}\n`);
  act(() => {
    for (const cb of wire.frames) cb(streamFrame(7, 0, bytes));
  });
}
const numbered = (count: number, from = 1): Fed[] =>
  Array.from({ length: count }, (_, i) => ({ text: `line ${from + i}` }));

async function setup(lines: Fed[], sources: LogSource[] = [source]) {
  const wire = new ProjectWire();
  const user = userEvent.setup();
  render(
    <RpcProvider client={wire.client}>
      <LogView sources={sources} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  await act(async () => wire.reply("logs.open", { streamId: 7 }));
  // One frame of the log stream is limited.
  for (let at = 0; at < lines.length; at += 500) deliver(wire, lines.slice(at, at + 500));
  return { wire, user };
}
function scrollTo(row: number) {
  const list = screen.getByRole("log");
  Object.defineProperty(list, "scrollTop", { configurable: true, writable: true, value: row * 24 });
  fireEvent.scroll(list);
}
const row = (n: number) => screen.getByText(`line ${n}`, { exact: true });
const pickedRows = () => [...document.querySelectorAll("[data-picked]")];
/** The request of the quote the dialog asked for. */
async function quoted(wire: ProjectWire) {
  await waitFor(() => expect(wire.requests("logs.quote")).toHaveLength(1));
  return wire.request("logs.quote").params as QuoteLogs;
}
const quoteButton = () => screen.getByRole("button", { name: "대화에 인용" });
async function pick(user: ReturnType<typeof userEvent.setup>, from: number, to: number) {
  await user.pointer({ keys: "[MouseLeft]", target: row(from) });
  scrollTo(to - 5);
  await user.keyboard("{Shift>}");
  await user.pointer({ keys: "[MouseLeft]", target: row(to) });
  await user.keyboard("{/Shift}");
}

describe("picking lines of a log", () => {
  it("keeps a range longer than the screen: press, scroll, Shift and press", async () => {
    const { wire, user } = await setup(numbered(5000));
    await user.pointer({ keys: "[MouseLeft]", target: row(10) });
    expect(pickedRows()).toHaveLength(0);
    scrollTo(4980);
    expect(screen.queryByText("line 10", { exact: true })).toBeNull();
    scrollTo(55);
    await user.keyboard("{Shift>}");
    await user.pointer({ keys: "[MouseLeft]", target: row(60) });
    await user.keyboard("{/Shift}");
    await user.click(quoteButton());
    const request = await quoted(wire);
    expect(request.lines).toHaveLength(51);
    expect(request.lines[0]!.text).toBe("line 10");
    expect(request.lines.at(-1)!.text).toBe("line 60");
    expect(request.skipped).toBe(0);
    expect(request.lines[0]!.at).toBe("2026-12-24 01:02:03 UTC");
  });

  it("takes whole lines for a drag over two and a double click on one", async () => {
    const { wire, user } = await setup(numbered(20));
    await user.pointer([
      { keys: "[MouseLeft>]", target: row(3), coords: at(2), offset: 2 },
      { target: row(4), coords: at(3), offset: 3 },
      "[/MouseLeft]",
    ]);
    expect(pickedRows()).toHaveLength(2);
    await user.dblClick(row(8));
    expect(pickedRows()).toHaveLength(1);
    await user.click(quoteButton());
    expect((await quoted(wire)).lines.map((line) => line.text)).toEqual(["line 8"]);
  });

  it("quotes the visible lines without a pick, not the ones drawn ahead", async () => {
    const { wire, user } = await setup(numbered(100));
    scrollTo(40);
    expect(row(34)).toBeInTheDocument();
    await user.click(quoteButton());
    const texts = (await quoted(wire)).lines.map((line) => line.text);
    expect(texts[0]).toBe("line 41");
    expect(texts.at(-1)).toBe("line 54");
    expect(texts).toHaveLength(14);
  });

  it("keeps the last 200 of 300 picked lines", async () => {
    const { wire, user } = await setup(numbered(400));
    await pick(user, 1, 300);
    await user.click(quoteButton());
    const request = await quoted(wire);
    expect(request.lines).toHaveLength(200);
    expect(request.skipped).toBe(100);
    expect(request.lines[0]!.text).toBe("line 101");
  });

  it.each([30, 66])("keeps 51 picked lines through a right press on line %i and quotes them", async (pressed) => {
    const { wire, user } = await setup(numbered(200));
    await pick(user, 10, 60);
    scrollTo(pressed - 8);
    const before = pickedRows().length;
    expect(before).toBeGreaterThan(0);
    await user.pointer({ keys: "[MouseRight]", target: row(pressed) });
    expect(pickedRows()).toHaveLength(before);
    await user.click(screen.getByRole("menuitem", { name: "대화에 인용" }));
    expect((await quoted(wire)).lines).toHaveLength(51);
  });

  it("inserts the entire offscreen run selection using the masked note preview", async () => {
    const run: LogSource = { kind: "run", runId: "picked-run" };
    const lines = numbered(300);
    lines[14]!.text = "fixture-value";
    const { wire, user } = await setup(
      lines.map((line) => ({ ...line, src: run })),
      [run],
    );
    await pick(user, 10, 240);
    scrollTo(275);
    expect(pickedRows()).toHaveLength(0);
    fireEvent.contextMenu(row(280));
    await user.click(screen.getByRole("menuitem", { name: "노트로 보내기" }));
    const text = lines
      .slice(9, 240)
      .map((line) => "2026-12-24 01:02:03 UTC stdout " + line.text)
      .join("\n");
    expect(useSendToNote.getState().parcel?.text).toBe(text);
    render(
      <RpcProvider client={wire.client}>
        <SendToNote />
      </RpcProvider>,
    );
    await act(async () => wire.reply("runtime.get", { run: { defId: "build" } }));
    const preview = { path: "build.md", rev: null, vault: "fixture", masked: 0, text: "build 실행 로그" };
    await waitFor(() => expect(wire.requests("notes.insert_preview")).toHaveLength(1));
    await act(async () => wire.reply("notes.insert_preview", preview));
    await waitFor(() => expect(wire.requests("notes.insert_preview")).toHaveLength(2));
    expect(wire.request("notes.insert_preview", -1).params).toMatchObject({
      text,
      sources: [{ kind: "run", id: run.runId, label: "build 실행" }],
    });
    const masked = text.replace("fixture-value", "[REDACTED]");
    await act(async () => wire.reply("notes.insert_preview", { ...preview, masked: 1, text: masked }));
    expect(screen.getByRole("textbox", { name: "넣을 글" })).toHaveValue(masked);
    await user.click(screen.getByRole("button", { name: "넣기" }));
    expect(wire.request("notes.insert").params).toMatchObject({ text: masked });
    await act(async () => wire.reply("notes.insert", { path: preview.path }));
    expect(useSendToNote.getState().parcel).toBeUndefined();
  });

  it("sends the picked lines to the transforms once rows of the pick left the screen", async () => {
    const { user } = await setup(numbered(200));
    await pick(user, 10, 60);
    expect(screen.queryByText("line 10", { exact: true })).toBeNull();
    fireEvent.contextMenu(row(58));
    const items = screen.getAllByRole("menuitem").map((item) => item.textContent);
    expect(items).toEqual(["변환 도구로 보내기", "대화에 인용", "노트로 보내기"]);
    await user.click(screen.getByRole("menuitem", { name: "변환 도구로 보내기" }));
    const sent = useTransformHandoff.getState().pending!.text.split("\n");
    expect(sent).toHaveLength(51);
    expect([sent[0], sent.at(-1)]).toEqual(["line 10", "line 60"]);
  });

  it("sends only the text selected inside one line", async () => {
    const { user } = await setup(numbered(20));
    await user.pointer([
      { keys: "[MouseLeft>]", target: row(3), coords: at(2), offset: 0 },
      { coords: { ...at(2), x: 140 }, offset: 4 },
      "[/MouseLeft]",
    ]);
    expect(pickedRows()).toHaveLength(1);
    const range = document.createRange();
    range.setStart(row(3).firstChild!, 0);
    range.setEnd(row(3).firstChild!, 4);
    window.getSelection()!.removeAllRanges();
    window.getSelection()!.addRange(range);
    fireEvent.contextMenu(row(3));
    await user.click(screen.getByRole("menuitem", { name: "변환 도구로 보내기" }));
    expect(useTransformHandoff.getState().pending!.text).toBe("line");
  });

  it("keeps the order and a title for each of three mixed sources", async () => {
    const other: LogSource = { kind: "file", path: "/owned/two.log" };
    const third: LogSource = { kind: "file", path: "/owned/three.log" };
    const { wire, user } = await setup(
      [{ text: "a1" }, { src: other, text: "b1" }, { src: third, text: "c1" }, { text: "a2" }],
      [source, other, third],
    );
    expect(screen.getByText("a1").closest("[data-source]")).toHaveAttribute("data-source", sourceKey(source));
    await user.click(quoteButton());
    const request = await quoted(wire);
    expect(request.lines.map((line) => line.text)).toEqual(["a1", "b1", "c1", "a2"]);
    expect(request.titles.map((title) => title.title)).toEqual([
      "/owned/app.log",
      "/owned/two.log",
      "/owned/three.log",
    ]);
  });

  it("asks once and keeps the frozen lines while 100 new ones arrive", async () => {
    const { wire, user } = await setup(numbered(5));
    await user.click(quoteButton());
    await quoted(wire);
    await act(async () => wire.reply("logs.quote", { text: "quoted", lines: 5, omitted: 0, masked: 0 }));
    deliver(wire, numbered(100, 6));
    expect(wire.requests("logs.quote")).toHaveLength(1);
    expect(screen.getByTestId("quote-text").textContent).toBe("quoted");
    expect(wire.requests("logs.quote")[0]).toMatchObject({ params: { lines: { length: 5 } } });
  });

  it("sends the screen's text of colour codes and NULs inside a value", async () => {
    const { wire, user } = await setup([{ text: "token=a\x1b[31mb\x1b[0mc" }, { text: "t\0o\0k\0e\0n\0=\0a\0b\0c\0" }]);
    await user.click(quoteButton());
    expect((await quoted(wire)).lines.map((line) => line.text)).toEqual(["token=abc", "token=abc"]);
  });

  it("drops the pick on Escape and on a new filter", async () => {
    const { user } = await setup(numbered(20));
    await user.dblClick(row(3));
    await user.keyboard("{Escape}");
    expect(pickedRows()).toHaveLength(0);
    await user.dblClick(row(4));
    expect(pickedRows()).toHaveLength(1);
    await user.click(screen.getByRole("button", { name: "필터 적용" }));
    expect(pickedRows()).toHaveLength(0);
  });

  it("has no quote button or menu item in a popout window", async () => {
    window.name = "popout-test";
    try {
      await setup(numbered(5));
      expect(screen.queryByRole("button", { name: "대화에 인용" })).toBeNull();
      const range = document.createRange();
      range.selectNodeContents(row(2));
      window.getSelection()!.addRange(range);
      fireEvent.contextMenu(row(2));
      expect(screen.getAllByRole("menuitem").map((item) => item.textContent)).toEqual([
        "변환 도구로 보내기",
        "노트로 보내기",
      ]);
    } finally {
      window.name = "";
    }
  });
});

describe("dragging over a log", () => {
  it("takes every row up to the last visible one in one jump past the list", async () => {
    const { user } = await setup(numbered(8));
    await user.pointer([
      { keys: "[MouseLeft>]", target: row(2), coords: at(1) },
      { target: document.body, coords: { x: -50, y: 900 } },
      "[/MouseLeft]",
    ]);
    expect(pickedRows()).toHaveLength(7);
  });

  it("follows the list that scrolls below a pointer held at the edge", async () => {
    const { user } = await setup(numbered(100));
    await user.pointer([
      { keys: "[MouseLeft>]", target: row(2), coords: at(1) },
      { target: document.body, coords: { x: 100, y: 900 } },
    ]);
    scrollTo(30);
    await waitFor(() => expect(row(44).closest("[data-picked]")).not.toBeNull());
    await user.pointer("[/MouseLeft]");
  });

  it("picks nothing for a press while other rows move under the pointer", async () => {
    const { wire, user } = await setup(numbered(8));
    await user.pointer({ keys: "[MouseLeft>]", target: row(2), coords: at(1) });
    deliver(wire, numbered(3, 9));
    scrollTo(3);
    await user.pointer([{ target: row(5), coords: at(1) }, "[/MouseLeft]"]);
    expect(pickedRows()).toHaveLength(0);
  });

  it("sends the picked lines, not a browser selection that grew past them", async () => {
    const { user } = await setup(numbered(20));
    await pick(user, 3, 5);
    scrollTo(0);
    const range = document.createRange();
    range.setStart(row(1).firstChild!, 0);
    range.setEnd(row(5).firstChild!, 6);
    window.getSelection()!.removeAllRanges();
    window.getSelection()!.addRange(range);
    fireEvent.contextMenu(row(4));
    await user.click(screen.getByRole("menuitem", { name: "변환 도구로 보내기" }));
    expect(useTransformHandoff.getState().pending!.text).toBe("line 3\nline 4\nline 5");
  });
});

it("drops the pick when the rows are replaced, not when the front is trimmed", () => {
  const made = (text: string): LogLine => ({ src: source, ts: "2026-12-24T00:00:00Z", stream: "stdout", text });
  const [a, b, c] = [made("a"), made("b"), made("c")];
  const { result, rerender } = renderHook((rows: LogRow[]) => useLogSelection(rows), { initialProps: [a, b, c] });
  const press = (line: LogLine, shiftKey: boolean) =>
    act(() => {
      const event = { button: 0, shiftKey, clientX: 0, clientY: 0, currentTarget: document.body };
      result.current.handlers(line).onPointerDown!(event as never);
      window.dispatchEvent(new Event("pointerup"));
    });
  press(b, false);
  rerender([b, c]);
  press(c, true);
  expect(result.current.picked()!.lines).toEqual([b, c]);
  press(b, false);
  const next = [made("a"), made("b"), made("c")];
  rerender(next);
  press(next[2]!, true);
  expect(result.current.picked()!.lines).toEqual([next[2]]);
});

it("picks nothing while the list shows no row under a drag", () => {
  const [a, b] = ["a", "b"].map(
    (text): LogLine => ({ src: source, ts: "2026-12-24T00:00:00Z", stream: "stdout", text }),
  ) as [LogLine, LogLine];
  const { result } = renderHook((rows: LogRow[]) => useLogSelection(rows), { initialProps: [b, a] });
  act(() => {
    const event = { button: 0, shiftKey: false, clientX: 0, clientY: 0, currentTarget: document.body };
    result.current.handlers(a).onPointerDown!(event as never);
  });
  act(() => {
    window.dispatchEvent(new MouseEvent("pointermove", { buttons: 1, clientY: 900 }));
    window.dispatchEvent(new Event("pointerup"));
  });
  expect(result.current.picked()).toBeNull();
});

it("leaves gap rows out and follows a buffer that drops lines in front", () => {
  const [a, b, c, d] = ["a", "b", "c", "d"].map(
    (text): LogLine => ({ src: source, ts: "2026-12-24T00:00:00Z", stream: "stdout", text }),
  ) as [LogLine, LogLine, LogLine, LogLine];
  const gap: LogRow = { gap: true };
  const { result, rerender } = renderHook((rows: LogRow[]) => useLogSelection(rows), {
    initialProps: [a, gap, b, c, d],
  });
  const press = (row: LogLine, shiftKey: boolean) =>
    act(() => {
      const event = { button: 0, shiftKey, clientX: 0, clientY: 0, currentTarget: document.body };
      result.current.handlers(row).onPointerDown!(event as never);
      window.dispatchEvent(new Event("pointerup"));
    });
  press(a, false);
  press(c, true);
  expect(result.current.picked()!.lines).toEqual([a, b, c]);
  rerender([b, c, d]);
  expect(result.current.picked()!.lines).toEqual([b, c]);
  rerender([d]);
  expect(result.current.picked()).toBeNull();
});

it("keeps the menu pick across rollover and resets the expired anchor", async () => {
  const { wire, user } = await setup(numbered(10000));
  await waitFor(() => expect(row(1)).toBeVisible());
  await user.dblClick(row(1));
  fireEvent.contextMenu(row(1));
  deliver(wire, numbered(2, 10001));
  await waitFor(() => expect(screen.queryByText("line 1", { exact: true })).toBeNull());
  await user.click(screen.getByRole("menuitem", { name: "대화에 인용" }));
  expect((await quoted(wire)).lines.map((l) => l.text)).toEqual(["line 1"]);
  await user.click(screen.getByRole("button", { name: "닫기" }));
  await user.keyboard("{Shift>}");
  await user.click(row(6));
  await user.keyboard("{/Shift}");
  expect(pickedRows()).toHaveLength(1);
});
it("quotes a native range by row identity", async () => {
  const { wire, user } = await setup(numbered(10));
  const range = document.createRange();
  range.selectNodeContents(row(4));
  window.getSelection()!.addRange(range);
  fireEvent.contextMenu(row(4));
  await user.click(screen.getByRole("menuitem", { name: "대화에 인용" }));
  expect((await quoted(wire)).lines.map((l) => l.text)).toEqual(["line 4"]);
});
