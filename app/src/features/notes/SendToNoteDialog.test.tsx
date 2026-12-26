import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { decodeFrame, streamFrame } from "../../rpc/frame";
import type { InsertNote, InsertPreview, InsertSource, LogSource, PreviewInsert } from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ToastHost, useToasts } from "../../ui";
import * as open from "../../workbench/open";
import { ProjectWire } from "../projects/test-wire";
import { LogView } from "../runs/LogView";
import { noteTarget } from "./notePaths";
import { SendToNote } from "./SendToNoteDialog";
import { answerParcel, sendToNote, useSendToNote } from "./sendToNote";
import { useNoteList } from "./useNoteList";

const BACKGROUND: Record<string, unknown> = {
  "notes.tree": {
    rev: "1",
    items: [
      { path: "운영", dir: true, title: "" },
      { path: "운영/장애 기록.md", dir: false, title: "장애 기록" },
    ],
    nextCursor: null,
    truncated: false,
  },
  "notes.templates": { items: [{ name: "장애 기록", path: "templates/장애 기록.md" }] },
  "system.info": { notesVaultReal: "/v" },
};
/** Answers what the window reads beside its own two questions. */
class NoteWire extends ProjectWire {
  /** What the daemon says to `notes.read`. */
  note: { result: { text: string } } | { error: { code: string } } = { result: { text: "앞의 글\n" } };
  send(frame: Uint8Array) {
    super.send(frame);
    const { id, method, params } = JSON.parse(new TextDecoder().decode(decodeFrame(frame).body));
    const result =
      method === "notes.insert_preview" && params.place.title === "노트"
        ? { text: params.text.replaceAll("hunter2", "[REDACTED]"), masked: 0, path: "노트.md", rev: null, vault: "a" }
        : BACKGROUND[method as string];
    if (result) queueMicrotask(() => this.deliver({ type: "response", id, result }));
    else if (method === "notes.read") queueMicrotask(() => this.deliver({ type: "response", id, ...this.note }));
  }
  /** What was asked for the text of the window. */
  looks() {
    return this.requests("notes.insert_preview")
      .map((request) => ({ id: request.id as number, ...(request.params as PreviewInsert) }))
      .filter(({ place }) => place.kind === "existing" || place.title !== "노트");
  }
  inserts() {
    return this.requests("notes.insert").map((request) => request.params as InsertNote);
  }
  async answer(id: unknown, result: InsertPreview) {
    await act(async () => this.deliver({ type: "response", id, result }));
  }
  /** Answers the last preview: the text as it came, unless something else is given. */
  async show(more: Partial<InsertPreview> = {}) {
    const last = this.looks().at(-1)!;
    const path = last.place.kind === "new" ? `${last.place.title}.md` : last.place.path;
    await this.answer(last.id, { text: last.text, masked: 0, path, rev: null, vault: "a", ...more });
  }
  async refuse(method: string, code: string) {
    await act(async () => this.deliver({ type: "response", id: this.request(method, -1).id, error: { code } }));
  }
}

const rev = (hash: string) => ({ hash, size: 1, mtimeNs: "1", ino: "1" });
const NOTE = "운영/장애 기록.md";
const PICKED = "stderr ERROR one\nstderr ERROR two";
const RUN: InsertSource = { kind: "run", id: "a1", label: "test 실행" };
let wire: NoteWire;

beforeEach(() => {
  localStorage.clear();
  localStorage.setItem(
    "devbox.notes",
    JSON.stringify({ version: 1, vaults: { "/v": { favorites: [], recent: [NOTE] } } }),
  );
  useNoteList.setState(useNoteList.getInitialState());
  useToasts.setState({ items: [] });
  useSendToNote.setState({ parcel: undefined });
  wire = new NoteWire();
});
afterEach(() => {
  cleanup();
  window.getSelection()?.removeAllRanges();
  vi.restoreAllMocks();
});

const field = () => screen.getByRole("textbox", { name: "넣을 글" });
const insertButton = () => screen.getByRole("button", { name: "넣기" });
const press = (name: string) => userEvent.click(screen.getByRole("button", { name }));
const looked = (count: number) => waitFor(() => expect(wire.looks()).toHaveLength(count));
const inserted = (count: number) => waitFor(() => expect(wire.inserts()).toHaveLength(count));

/** The window open for a text, before the answer to its preview. */
async function openWindow(text = PICKED, sources = [RUN]) {
  render(
    <RpcProvider client={wire.client}>
      <SendToNote />
      <ToastHost />
    </RpcProvider>,
  );
  act(() => sendToNote({ text, sources: Promise.resolve(sources) }));
  await looked(1);
}
/** The window with an existing note chosen, and shown at the version `a`. */
async function openAtNote() {
  await openWindow();
  await wire.show({ text: "가린 글", masked: 2 });
  await userEvent.click(screen.getByRole("radio", { name: "있는 노트" }));
  await userEvent.click(await screen.findByRole("button", { name: "장애 기록 운영" }));
  await looked(2);
  await wire.show({ rev: rev("a") });
}

test("the_first_choice_goes_to_the_first_target", async () => {
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(320);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(900);
  Object.defineProperty(HTMLElement.prototype, "scrollTo", { configurable: true, value: vi.fn() });
  const source = (runId: string): LogSource => ({ kind: "run", runId });
  const [first, second] = [[source("a1")], [source("b2")]];
  const page = (log: LogSource[] | null) => (
    <RpcProvider client={wire.client}>
      {log && <LogView sources={log} />}
      <SendToNote />
    </RpcProvider>
  );
  const { rerender } = render(page(first));
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  await act(async () => wire.reply("logs.open", { streamId: 7 }));
  const print = (...texts: string[]) =>
    act(async () => {
      for (const text of texts) {
        const line = { src: first[0], ts: "2026-12-24T05:03:13Z", stream: "stderr", text };
        for (const cb of wire.frames) cb(streamFrame(7, 0, new TextEncoder().encode(`${JSON.stringify(line)}\n`)));
      }
    });
  await print("ERROR one", "ERROR two");
  const range = document.createRange();
  range.setStart((await screen.findByText("ERROR one")).firstChild!, 3);
  range.setEnd((await screen.findByText("ERROR two")).firstChild!, 5);
  window.getSelection()?.addRange(range);
  fireEvent.contextMenu(screen.getByText("ERROR two"));
  await print("ERROR three");
  fireEvent.click(screen.getByRole("menuitem", { name: "노트로 보내기" }));
  await waitFor(() => expect(wire.requests("runtime.get")).toHaveLength(1));
  // The log goes on, shows another run, and is taken away.
  await print("ERROR four");
  rerender(page(second));
  rerender(page(null));
  expect(wire.request("runtime.get").params).toEqual({ runId: "a1" });
  await act(async () => wire.reply("runtime.get", { run: { defId: "test" } }));
  await looked(1);
  const line = (text: string) => `2026-12-24 05:03:13 UTC stderr ${text}`;
  const text = `${line("ERROR one")}\n${line("ERROR two")}`;
  expect(wire.looks()[0]).toMatchObject({
    text,
    sources: [{ kind: "run", id: "a1", label: "test 실행" }],
    place: { kind: "new", title: "test 실행 로그", template: null },
  });
  await wire.show();
  await userEvent.click(screen.getByRole("radio", { name: "있는 노트" }));
  await userEvent.click(await screen.findByRole("button", { name: "장애 기록 운영" }));
  await looked(2);
  expect(wire.looks()[1]).toMatchObject({ text, sources: [], place: { kind: "existing", path: NOTE } });
  await wire.show({ rev: rev("a") });
  expect(screen.getByText(`‘${NOTE}’의 맨 끝에 넣습니다.`)).toBeVisible();

  await press("넣기");
  await inserted(1);
  expect(wire.inserts()[0]).toMatchObject({ text, target: { kind: "existing", path: NOTE, rev: rev("a") } });
  // The note changed meanwhile: what was chosen stays, and the next press takes the version of now.
  await wire.refuse("notes.insert", "notes.insert_target_changed");
  await looked(3);
  expect(screen.getByRole("alert")).toHaveTextContent("넣을 노트가 그사이 바뀌었습니다.");
  expect(insertButton()).toBeDisabled();
  await wire.show({ rev: rev("b") });
  expect(field()).toHaveValue(text);
  expect(screen.getByRole("button", { name: "장애 기록 운영" })).toHaveAttribute("aria-pressed", "true");
  expect(screen.getByRole("alert")).toHaveTextContent("넣을 노트가 그사이 바뀌었습니다.");
  await press("넣기");
  await inserted(2);
  const [before, after] = wire.inserts();
  expect(after).toMatchObject({ text, target: { kind: "existing", path: NOTE, rev: rev("b") } });
  expect(before!.operationId).toMatch(/^[0-9a-f]{32}$/);
  expect(after!.operationId).toMatch(/^[0-9a-f]{32}$/);
  expect(after!.operationId).not.toBe(before!.operationId);
});

test("the picked text is on no screen before the daemon answered, and a late press sends it nowhere", async () => {
  await openWindow("비밀 hunter2");
  expect(screen.getByText("확인하는 중…")).toBeVisible();
  expect(field()).toHaveValue("");
  expect(field()).toHaveAttribute("readonly");
  expect(document.body).not.toHaveTextContent("hunter2");
  expect(insertButton()).toBeDisabled();
  await wire.show({ text: "비밀 [REDACTED]", masked: 1 });
  expect(field()).toHaveValue("비밀 [REDACTED]");
  expect(field()).not.toHaveAttribute("readonly");
  expect(screen.getByText("비밀 값 1곳을 가렸습니다.")).toBeVisible();
  expect(insertButton()).toBeEnabled();
});

test("a stored value in the name of a source is in no title", async () => {
  await openWindow(PICKED, [{ kind: "log", label: "/log/hunter2.log" }]);
  await wire.show();
  expect(screen.getByRole("textbox", { name: "제목" })).toHaveValue("/log/[REDACTED].log 로그");
  for (const { params } of wire.requests("notes.insert_preview"))
    expect((params as { place: unknown }).place).not.toMatchObject({ title: expect.stringContaining("hunter2") });
});

test.each<[InsertSource, string]>([
  [{ ...RUN, label: "[x](https://evil.example) 실행" }, "x(https://evil.example) 실행 로그"],
  [{ kind: "log", label: "/log/[[a]] <img src=x>`b`\\.log" }, "/log/a img src=x>b.log 로그"],
  [{ kind: "task", id: "t1", label: "![x][y] <!-- z" }, "!xy !-- z"],
  // A mask is a label too, once something stands right behind it that a link goes on with.
  [{ kind: "task", id: "t1", label: "[hunter2](https://evil.example)" }, "[REDACTED] (https://evil.example)"],
  [{ kind: "task", id: "t1", label: "[REDACTED]: https://evil.example" }, "[REDACTED] : https://evil.example"],
])("a name of others is plain text in the heading of the note (%#)", async (source, title) => {
  await openWindow(PICKED, [source]);
  await wire.show();
  expect(wire.looks()[0]!.place).toMatchObject({ title });
  expect(screen.getByRole("textbox", { name: "제목" })).toHaveValue(title);
});

test("a new note: what is written is what the daemon said, and the message has its path", async () => {
  const opened = vi.spyOn(open, "openTarget").mockReturnValue(true);
  await openWindow();
  expect(wire.looks()[0]!.place).toEqual({ kind: "new", folder: "", title: "test 실행 로그", template: null });
  await wire.show({ path: "test 실행 로그.md" });
  expect(screen.getByText("‘test 실행 로그.md’를 만들어 넣습니다.")).toBeVisible();
  const template = await screen.findByRole("radio", { name: "장애 기록" });
  // Two changes in a row are one question.
  fireEvent.change(screen.getByRole("combobox", { name: "폴더" }), { target: { value: "운영" } });
  fireEvent.click(template);
  await looked(2);
  await wire.show({ path: "운영/test 실행 로그.md" });
  expect(screen.getByText("‘운영/test 실행 로그.md’를 만들어 넣습니다. 템플릿의 글 아래에 들어갑니다.")).toBeVisible();
  // Enter in the title is no answer to "넣기".
  await userEvent.type(screen.getByRole("textbox", { name: "제목" }), "{Enter}");
  expect(wire.inserts()).toHaveLength(0);
  await press("넣기");
  await inserted(1);
  expect(wire.inserts()[0]!.target).toEqual({
    kind: "new",
    folder: "운영",
    title: "test 실행 로그",
    template: "장애 기록",
  });
  await act(async () => wire.reply("notes.insert", { path: "운영/test 실행 로그 2.md", rev: rev("n") }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByText("‘운영/test 실행 로그 2.md’에 넣었습니다.")).toBeVisible();
  await press("노트 열기");
  expect(opened).toHaveBeenCalledWith(noteTarget("운영/test 실행 로그 2.md"));
});

test("two presses are one request, and nothing closes the window meanwhile", async () => {
  await openAtNote();
  const button = insertButton();
  act(() => {
    button.click();
    button.click();
  });
  await inserted(1);
  await userEvent.keyboard("{Escape}");
  expect(screen.getByRole("dialog")).toBeVisible();
  expect(screen.getByRole("button", { name: "닫기" })).toBeDisabled();
  await act(async () => {});
  expect(wire.inserts()).toHaveLength(1);
});

test("after a lost answer only the user asks for a lookup of the same operation", async () => {
  await openAtNote();
  await press("넣기");
  await inserted(1);
  await act(async () => wire.close());
  expect(
    await screen.findByText("노트에 넣었는지 확인하지 못했습니다. 아래에 보이는 노트의 끝에 글이 있는지 먼저 보세요."),
  ).toBeVisible();
  expect(field()).toBeDisabled();
  expect(insertButton()).toBeDisabled();
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(wire.inserts()).toHaveLength(1);

  await press("같은 작업 다시 확인");
  await inserted(2);
  expect(wire.inserts()[0]).toMatchObject({ vault: "a", checkOnly: false });
  expect(wire.inserts()[1]).toEqual({ ...wire.inserts()[0], checkOnly: true });
  await wire.refuse("notes.insert", "notes.append_uncertain");
  expect(screen.getByRole("button", { name: "같은 작업 다시 확인" })).toBeEnabled();
  expect(field()).toBeDisabled();

  await press("다시 작성");
  expect(field()).toBeEnabled();
  expect(field()).toHaveValue("가린 글");
  await press("넣기");
  await inserted(3);
  expect(wire.inserts()[2]!.operationId).not.toBe(wire.inserts()[0]!.operationId);
});

test("an unknown error is no refusal, and closing then says that nobody knows", async () => {
  await openAtNote();
  await press("넣기");
  await inserted(1);
  await wire.refuse("notes.insert", "internal");
  expect(screen.getByRole("button", { name: "같은 작업 다시 확인" })).toBeVisible();
  await press("닫기");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByText(`‘${NOTE}’에 넣었는지 확인하지 못했습니다.`)).toBeVisible();
  expect(screen.getByRole("button", { name: "노트 열기" })).toBeVisible();
});

test("while the result is not known the window shows the end of the note, as it is written", async () => {
  await openAtNote();
  const lines = Array.from({ length: 30 }, (_, index) => `줄 ${index}`);
  wire.note = { result: { text: `${lines.join("\r\n")}\r\n<b>**끝**</b>\r\n\r\n` } };
  await press("넣기");
  await inserted(1);
  expect(wire.requests("notes.read")).toHaveLength(0);
  await wire.refuse("notes.insert", "internal");
  const end = within(screen.getByRole("region", { name: "노트의 끝" }));
  const text = await end.findByText(/줄 29/);
  expect(text.textContent).toBe(`${lines.slice(11).join("\n")}\n<b>**끝**</b>`);
  expect(wire.request("notes.read").params).toEqual({ path: NOTE });
  expect(screen.queryByRole("button", { name: "노트 열기" })).toBeNull();
  // Asked again and still not known: the note is read anew.
  wire.note = { result: { text: "stderr ERROR two\n" } };
  await press("같은 작업 다시 확인");
  await inserted(2);
  await wire.refuse("notes.insert", "notes.append_uncertain");
  expect(await end.findByText("stderr ERROR two")).toBeVisible();
  expect(wire.requests("notes.read")).toHaveLength(2);
  // Reading it sends nothing.
  expect(wire.inserts()).toHaveLength(2);
});

test("after a lost connection the end is read once there is one again, and a failed read is said", async () => {
  wire.note = { error: { code: "notes.disabled" } };
  await openAtNote();
  await press("넣기");
  await inserted(1);
  await act(async () => wire.close());
  const end = within(await screen.findByRole("region", { name: "노트의 끝" }));
  expect(end.getByText("연결이 끊겨 노트의 끝을 아직 읽지 못했습니다.")).toBeVisible();
  await act(async () => wire.connect());
  expect(await end.findByText(/^노트의 끝을 읽지 못했습니다\. ./)).toBeVisible();
  expect(wire.inserts()).toHaveLength(1);
  for (const name of ["같은 작업 다시 확인", "다시 작성"]) expect(screen.getByRole("button", { name })).toBeEnabled();
});

test("an uncertain name stays unconfirmed and [다시 작성] previews a fresh name", async () => {
  await openWindow();
  await wire.show();
  await press("넣기");
  await inserted(1);
  await wire.refuse("notes.insert", "internal");
  expect(await screen.findByText(/미리 본 경로에 저장됐는지/)).toBeVisible();
  expect(wire.requests("notes.read")).toHaveLength(0);
  await press("다시 작성");
  await looked(2);
  expect(insertButton()).toBeDisabled();
  await wire.show({ path: "test 실행 로그 2.md" });
  expect(screen.getByText("‘test 실행 로그 2.md’를 만들어 넣습니다.")).toBeVisible();
  expect(screen.queryByRole("region", { name: "노트의 끝" })).toBeNull();
  expect(field()).toHaveValue(PICKED);
  await press("넣기");
  await inserted(2);
  expect(wire.inserts()[1]!.operationId).not.toBe(wire.inserts()[0]!.operationId);
});

test("asked again, busy and disabled say nothing of the first request; a refusal after its record does", async () => {
  await openAtNote();
  await press("넣기");
  await inserted(1);
  await wire.refuse("notes.insert", "internal");
  for (const [index, code] of ["notes.busy", "notes.disabled"].entries()) {
    await press("같은 작업 다시 확인");
    await inserted(index + 2);
    await wire.refuse("notes.insert", code);
    expect(field()).toBeDisabled();
    expect(screen.getByRole("button", { name: "다시 작성" })).toBeVisible();
  }
  await press("같은 작업 다시 확인");
  await inserted(4);
  await wire.refuse("notes.insert", "notes.open_unsaved");
  expect(field()).toBeEnabled();
  expect(screen.queryByRole("button", { name: "같은 작업 다시 확인" })).toBeNull();
});

test("a changed text is looked at first, and stops when the daemon would write another", async () => {
  await openAtNote();
  await userEvent.type(field(), " hunter2");
  await press("넣기");
  await looked(3);
  expect(wire.looks()[2]).toMatchObject({ text: "가린 글 hunter2", sources: [] });
  await wire.show({ text: "가린 글 [REDACTED]", masked: 1, rev: rev("a") });
  expect(wire.inserts()).toHaveLength(0);
  expect(field()).toHaveValue("가린 글 [REDACTED]");
  expect(screen.getByRole("alert")).toHaveTextContent("넣을 글이나 노트가 바뀌었습니다. 확인하고 다시 누르세요.");
  await press("넣기");
  await inserted(1);
  expect(wire.inserts()[0]!.text).toBe("가린 글 [REDACTED]");
});

test.each([
  ["path", { path: "운영/다른.md", rev: rev("a") }],
  ["version", { rev: rev("b") }],
])("a changed text stops as well when only the %s is another", async (_, next) => {
  await openAtNote();
  await userEvent.type(field(), "!");
  await press("넣기");
  await looked(3);
  await wire.show(next);
  expect(wire.inserts()).toHaveLength(0);
  expect(screen.getByRole("alert")).toHaveTextContent("넣을 글이나 노트가 바뀌었습니다.");
});

test.each(["고친 글", "고친 글\n\n"])(
  "a changed text the daemon takes as it is goes in with one press (%j)",
  async (text) => {
    await openAtNote();
    await userEvent.clear(field());
    await userEvent.type(field(), text);
    await press("넣기");
    await looked(3);
    await wire.show({ text: "고친 글", rev: rev("a") });
    await inserted(1);
    // The daemon refuses the blank lines it took away.
    expect(wire.inserts()[0]!.text).toBe("고친 글");
  },
);

test("a late answer to an earlier place does not stand over the later one", async () => {
  await openWindow();
  await wire.show();
  const title = screen.getByRole("textbox", { name: "제목" });
  await userEvent.type(title, "A");
  await looked(2);
  await userEvent.type(title, "B");
  await looked(3);
  const [, early, late] = wire.looks();
  await wire.answer(late!.id, { text: PICKED, masked: 0, path: "late.md", rev: null, vault: "a" });
  await wire.answer(early!.id, { text: PICKED, masked: 0, path: "early.md", rev: null, vault: "a" });
  expect(screen.getByText("‘late.md’를 만들어 넣습니다.")).toBeVisible();
});

test("no note is chosen by itself, and what was masked at first stays said", async () => {
  await openWindow();
  await wire.show({ text: "가린 글", masked: 2 });
  await userEvent.click(screen.getByRole("radio", { name: "있는 노트" }));
  const row = await screen.findByRole("button", { name: "장애 기록 운영" });
  expect(row).toHaveAttribute("aria-pressed", "false");
  expect(insertButton()).toBeDisabled();
  expect(wire.looks()).toHaveLength(1);
  await userEvent.click(row);
  await looked(2);
  await wire.show({ rev: rev("a") });
  expect(screen.getByText("비밀 값 2곳을 가렸습니다.")).toBeVisible();
  // Back at the new note, its title is still there.
  await userEvent.click(screen.getByRole("radio", { name: "새 노트" }));
  expect(screen.getByRole("textbox", { name: "제목" })).toHaveValue("test 실행 로그");
});

test("a first preview that failed says why and can be asked again", async () => {
  await openWindow();
  await wire.refuse("notes.insert_preview", "secrets_locked");
  expect(screen.getByRole("alert")).toHaveTextContent("비밀 값을 아직 열지 못했습니다.");
  expect(field()).toHaveValue("");
  expect(insertButton()).toBeDisabled();
  await press("다시 확인");
  await looked(2);
  expect(wire.looks()[1]).toMatchObject({ text: PICKED, sources: [RUN] });
  await wire.show();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(insertButton()).toBeEnabled();
});

test("Escape closes the window, but not over a changed text or in the middle of a syllable", async () => {
  await openWindow();
  await wire.show();
  fireEvent.compositionStart(field());
  await userEvent.keyboard("{Escape}");
  expect(screen.getByRole("dialog")).toBeVisible();
  fireEvent.compositionEnd(field());
  await userEvent.keyboard("{Escape}");
  expect(screen.queryByRole("dialog")).toBeNull();

  act(() => sendToNote({ text: PICKED, sources: Promise.resolve([RUN]) }));
  await looked(2);
  await wire.show();
  await userEvent.type(field(), "{Enter}더");
  await userEvent.keyboard("{Escape}");
  expect(field()).toHaveValue(`${PICKED}\n더`);
  await press("닫기");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(wire.inserts()).toHaveLength(0);
});

test("a text for a note does not push out the one the window is open for", async () => {
  await openWindow();
  act(() => sendToNote({ text: "다른 글", sources: Promise.resolve([]) }));
  await wire.show();
  expect(field()).toHaveValue(PICKED);
});

test("an answer goes with its Markdown and the task as its one source", async () => {
  const markdown = "## 까닭\n\n`src/a.ts:3`에서 **끝**납니다.\n";
  const parcel = answerParcel({ id: "c0ffee", title: "디스크 고치기" }, markdown);
  expect(parcel.text).toBe(markdown);
  expect(await parcel.sources).toEqual([{ kind: "task", id: "c0ffee", label: "디스크 고치기" }]);
  await openWindow(parcel.text, await parcel.sources);
  expect(wire.looks()[0]).toMatchObject({ text: markdown, place: { kind: "new", title: "디스크 고치기" } });
});

test("a window of its own offers no note to open", async () => {
  window.name = "popout-1";
  try {
    await openAtNote();
    await press("넣기");
    await inserted(1);
    await wire.refuse("notes.insert", "internal");
    expect(screen.queryByRole("button", { name: "노트 열기" })).toBeNull();
    await press("같은 작업 다시 확인");
    await inserted(2);
    await act(async () => wire.reply("notes.insert", { path: NOTE, rev: rev("c") }));
    expect(screen.getByText(`‘${NOTE}’에 넣었습니다.`)).toBeVisible();
    expect(screen.queryByRole("button", { name: "노트 열기" })).toBeNull();
  } finally {
    window.name = "";
  }
});

test("a secret title is replaced and requires another title", async () => {
  await openWindow();
  await wire.show();
  const title = screen.getByRole("textbox", { name: "제목" });
  fireEvent.change(title, { target: { value: "owned_value" } });
  await looked(2);
  await wire.refuse("notes.insert_preview", "notes.insert_title_has_secret");
  expect(title).toHaveValue("[REDACTED]");
  expect(insertButton()).toBeDisabled();
  expect(screen.queryByRole("button", { name: "다시 확인" })).toBeNull();
  fireEvent.change(title, { target: { value: "safe" } });
  await looked(3);
  await wire.show();
  expect(insertButton()).toBeEnabled();
});

test("an uncertain new name is never read or opened as the result", async () => {
  await openWindow();
  await wire.show();
  await press("넣기");
  await inserted(1);
  await wire.refuse("notes.insert", "notes.append_uncertain");
  expect(wire.requests("notes.read")).toHaveLength(0);
  expect(screen.getByRole("button", { name: "같은 작업 다시 확인" })).toBeEnabled();
  await press("닫기");
  expect(screen.queryByRole("button", { name: "노트 열기" })).toBeNull();
});

test("a daemon restart retires the last destination before a press can write", async () => {
  await openAtNote();
  await act(async () => wire.close());
  wire.client.daemonId = "old";
  await act(async () => wire.connect());
  expect(insertButton()).toBeDisabled();
  expect(field()).toHaveValue("가린 글");
});

test("a different vault in a second preview requires a fresh destination", async () => {
  await openWindow();
  await wire.show({ vault: "a" });
  fireEvent.change(field(), { target: { value: "edited" } });
  await press("넣기");
  await looked(2);
  await wire.show({ vault: "b" });
  expect(insertButton()).toBeDisabled();
  expect(wire.inserts()).toHaveLength(0);
  expect(field()).toHaveValue("edited");
  expect(screen.getByRole("radio", { name: "있는 노트" })).toBeChecked();
});

test("a default title made from escaped Markdown is masked again before it appears", async () => {
  render(
    <RpcProvider client={wire.client}>
      <SendToNote />
    </RpcProvider>,
  );
  act(() => sendToNote(answerParcel({ id: "a", title: "hun\\ter2" }, "body")));
  const title = await screen.findByRole("textbox", { name: "제목" });
  expect(title).toHaveValue("[REDACTED]");
  expect(insertButton()).toBeDisabled();
  expect(wire.looks()).toHaveLength(0);
  fireEvent.change(title, { target: { value: "new" } });
  await looked(1);
  await wire.show();
  expect(field()).toHaveValue("body");
});
