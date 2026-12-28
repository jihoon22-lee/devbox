import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ChatAsk, ChatItemBody, ItemStatus, RequestState, TimelineItem } from "../../../rpc/gen/rpc";
import { SendToNote } from "../../notes/SendToNoteDialog";
import { useSendToNote } from "../../notes/sendToNote";
import { ProjectWire } from "../../projects/test-wire";
import * as words from "./chatText";
import { openedOf } from "./opened";
import { answerRow, mountList, openRow, requestRow, row, rpcWrapper, sizedList, timelinePage } from "./testing";

vi.mock("./chatText", async (original) => {
  const actual = await original<typeof words>();
  return { ...actual, openTail: vi.fn(actual.openTail), rowName: vi.fn(actual.rowName) };
});

beforeEach(() => {
  sizedList({ width: 800, height: 600, row: 100 });
  openedOf("a").clear();
});
afterEach(() => {
  cleanup();
  useSendToNote.setState({ parcel: undefined });
  localStorage.clear();
});

const output = (text = "", leftOut = 0) => ({ text, leftOut });
const mount = (...items: TimelineItem[]) => mountList(timelinePage(items, 1));
const shown = (body: ChatItemBody) => mount(row(1, body));
const text = () => screen.getByRole("log").textContent ?? "";
const fold = (name: RegExp) => screen.getByRole("button", { name });

test("a user's instruction is named 나", async () => {
  await shown({ kind: "user", text: "고쳐 줘\n지금" });
  expect(screen.getByText("나")).toBeInTheDocument();
  expect(text()).toContain("고쳐 줘\n지금");
});

test("only a finished answer sends its Markdown and its task to the note preview", async () => {
  const chat = await mount(openRow(1, "앞", 1));
  const action = () => screen.queryByRole("button", { name: "노트로 보내기" });
  expect(action()).toBeNull();
  const text = "앞 **강조**\n\n- 항목";
  await chat.push(row(1, { kind: "answer", text, questions: [] }));
  expect(action()).toBeInTheDocument();
  const wire = new ProjectWire();
  render(<SendToNote />, { wrapper: rpcWrapper(wire) });
  fireEvent.click(action()!);
  // The name is masked separately, before it becomes a title.
  const preview = "notes.insert_preview";
  await waitFor(() => expect(wire.request(preview).params).toMatchObject({ text: "작업 a", sources: [] }));
  await act(async () => wire.reply(preview, { text: "작업 a", masked: 0, path: "노트.md", rev: null }));
  await waitFor(() =>
    expect(wire.request(preview, 1).params).toMatchObject({
      text,
      sources: [{ kind: "task", id: "a", label: "작업 a" }],
      place: { kind: "new", title: "작업 a" },
    }),
  );
  expect(screen.getByRole("textbox", { name: "넣을 글" })).toHaveValue("");
  expect(wire.requests("notes.insert")).toHaveLength(0);
});

test("an answer lists the choices of its questions as text", async () => {
  await shown({
    kind: "answer",
    text: "어느 쪽일까요?",
    questions: [
      {
        name: "side",
        label: "방향",
        kind: "one",
        options: [
          { value: "l", label: "왼쪽" },
          { value: "r", label: "오른쪽" },
        ],
        preset: [],
        required: true,
        other: false,
        secret: false,
      },
    ],
  });
  expect(text()).toContain("어느 쪽일까요?");
  expect(text()).toContain("방향: 왼쪽, 오른쪽");
});

test("thinking is folded and a plan is not", async () => {
  await mount(row(1, { kind: "thinking", text: "살펴본다" }), row(2, { kind: "plan", text: "1. 고친다" }));
  expect(screen.getAllByRole("button", { expanded: false })).toEqual([fold(/^생각/)]);
  expect(screen.getByText("계획")).toBeInTheDocument();
  expect(screen.getByRole("listitem")).toHaveTextContent("고친다");
});

test("a thinking without a text has no height once it is closed", async () => {
  const chat = await mount(row(1, { kind: "thinking", text: "" }, { open: true }), answerRow(2));
  const article = () => chat.log().querySelector("[data-row='1']");
  expect(article()).toBeVisible();
  await chat.push(row(1, { kind: "thinking", text: "" }));
  expect(article()).toBeInTheDocument();
  expect(article()).not.toBeVisible();
});

test("answers, thinking and plans are Markdown, the user's words are characters", async () => {
  const long = `${"긴 줄\n\n".repeat(20_000)}**끝**`;
  await mount(
    row(1, { kind: "user", text: "**그대로**" }),
    row(2, { kind: "thinking", text: "**생각**" }),
    row(3, { kind: "plan", text: "첫 줄\n둘째 줄" }),
    row(4, { kind: "answer", text: long, questions: [] }, { open: true }),
  );
  fireEvent.click(fold(/^생각/));
  expect(screen.getByText("**그대로**")).toBeInTheDocument();
  expect(screen.getByText("생각", { selector: "strong" })).toBeInTheDocument();
  expect(screen.getByText(/첫 줄/, { selector: "p" }).textContent).toBe("첫 줄\n둘째 줄");
  // The timeline can arrive before the long answer has been parsed and formatted.
  const end = await screen.findByText("끝", { selector: "[data-row='4'] [data-markdown]:not([data-reading]) strong" });
  expect(end).toBeInTheDocument();
  expect(end.closest("[data-markdown]")?.textContent?.match(/긴 줄/g)?.length).toBe(20_000);
  expect(screen.queryByText("앞부분은 끝난 뒤에 보입니다")).not.toBeInTheDocument();
});

test.each<[RequestState, string]>([
  [{ type: "open" }, "답을 기다립니다"],
  [{ type: "answering", answer: { type: "choice", choice: "allowOnce" } }, "답을 보내는 중…"],
  [{ type: "answered", answer: { type: "choice", choice: "allowOnce" } }, "허용함"],
  [{ type: "answered", answer: { type: "choice", choice: "allowChat" } }, "이 대화에서 계속 허용함"],
  [{ type: "answered", answer: { type: "choice", choice: "refuse" } }, "거절함"],
  [{ type: "answered", answer: { type: "choice", choice: "refuseAndStop" } }, "거절함"],
  [{ type: "answered", answer: { type: "choice", choice: "accept" } }, "답함"],
  [{ type: "answered", answer: { type: "fields", fields: [] } }, "답함"],
  [{ type: "gone" }, "답하지 않고 끝난 요청입니다"],
])("a request in state %o says %s", async (state, line) => {
  await mount(requestRow(1, state));
  expect(screen.getByText(line)).toBeInTheDocument();
  expect(text()).toContain("rm -rf build");
});

test("a permission names its folder, reason and files, and a question its fields", async () => {
  await mount(
    row(1, {
      kind: "request",
      id: "p",
      ask: {
        type: "permission",
        action: "files",
        subject: "파일 변경",
        folder: "/elsewhere",
        reason: "설정을 고칩니다",
        files: [{ path: "x.toml", change: { type: "edit" }, diff: "-a", leftOut: 0 }],
      },
      answers: ["allowOnce"],
      complete: true,
      state: { type: "gone" },
    }),
    row(2, {
      kind: "request",
      id: "f",
      ask: {
        type: "question",
        text: "알려 주세요",
        fields: [
          {
            name: "n",
            label: "이름",
            kind: "text",
            options: [],
            preset: [],
            required: true,
            other: false,
            secret: false,
          },
        ],
      },
      answers: ["accept"],
      complete: true,
      state: { type: "open" },
    }),
  );
  for (const line of ["파일 변경", "/elsewhere", "설정을 고칩니다", "수정 x.toml", "알려 주세요", "이름"])
    expect(text()).toContain(line);
});

test.each<[ItemStatus, string]>([
  ["running", "문맥을 압축하는 중…"],
  ["done", "문맥을 압축했습니다"],
  ["failed", "문맥을 압축하지 못했습니다"],
  ["refused", "문맥을 압축하지 못했습니다"],
  ["stopped", "문맥 압축을 중단했습니다"],
])("a compaction that is %s says so", async (status, line) => {
  await shown({ kind: "compaction", status });
  expect(screen.getByText(line)).toBeInTheDocument();
});

test("a notice and a hidden item are worded", async () => {
  await mount(
    row(1, { kind: "notice", level: "warning", code: "turnStopped", text: "" }),
    row(2, { kind: "hidden", name: "web_search" }),
  );
  expect(screen.getByText("답변을 중단했습니다")).toBeInTheDocument();
  expect(screen.getByText("표시하지 않는 항목: web_search")).toBeInTheDocument();
});

test("markup and links of a tool are characters", async () => {
  const hostile = '<img src=x onerror="alert(1)"> [글](javascript:alert(1))';
  await mount(
    row(1, { kind: "answer", text: hostile, questions: [] }),
    row(2, { kind: "command", command: hostile, output: output(hostile), status: "done" }),
  );
  expect(text()).toContain(`$ ${hostile}`);
  fireEvent.click(fold(/^\$/));
  // The line, the command and its output.
  expect(text().split(hostile)).toHaveLength(4);
  expect(text()).toContain('<img src=x onerror="alert(1)"> 글');
  expect(screen.getByRole("log").querySelectorAll("img, a, [href]")).toHaveLength(0);
});

test("a hidden character stays written as the daemon wrote it", async () => {
  const subject = "rm \\u{202e}txt.sh";
  await mount(
    row(1, {
      kind: "request",
      id: "q",
      ask: { type: "permission", action: "command", subject, files: [] },
      answers: ["refuse"],
      complete: true,
      state: { type: "open" },
    }),
    row(2, { kind: "command", command: subject, output: output(), status: "done" }),
  );
  expect(screen.getByText(subject)).toBeInTheDocument();
  expect(screen.getByText(`$ ${subject}`)).toBeInTheDocument();
  expect(text()).not.toContain("\u202e");
});

test("two questions of one name are two lines", async () => {
  const errors = vi.spyOn(console, "error").mockImplementation(() => {});
  const field = (label: string) => ({
    name: "q",
    label,
    kind: "text" as const,
    options: [],
    preset: [],
    required: false,
    other: false,
    secret: false,
  });
  const fields = [field("하나"), field("둘")];
  await mount(
    row(1, { kind: "answer", text: "", questions: fields }),
    row(2, {
      kind: "request",
      id: "q",
      ask: { type: "question", text: "?", fields },
      answers: [],
      complete: true,
      state: { type: "gone" },
    }),
  );
  expect(screen.getAllByText("하나")).toHaveLength(2);
  expect(errors).not.toHaveBeenCalled();
});

const command = (position: number, text: string, over: Partial<TimelineItem> = {}) =>
  row(position, { kind: "command", command: "ls", output: output(text), status: "running" }, { open: true, ...over });
/** The rows that were drawn, by their kind. */
const draws = () => vi.mocked(words.rowName).mock.calls.map(([body]) => body.kind);

test("a_flood_draws_only_its_end", async () => {
  const closed = row(1, { kind: "notice", level: "info", code: "turnStopped", text: "" });
  const chat = await mount(closed, command(2, ""));
  fireEvent.click(fold(/^\$ ls/));
  const piece = `${"x".repeat(1023)}\n`.repeat(16);
  vi.mocked(words.rowName).mockClear();
  for (let part = 1; part <= 64; part++) await chat.piece(2, part, piece);
  expect(draws().length).toBeGreaterThan(0);
  expect(draws().length).toBeLessThanOrEqual(64);
  expect(draws()).not.toContain("notice");
  const body = () => screen.getByText(/x{1000}/).textContent ?? "";
  // The end of it, as it will be once the command has ended.
  expect(body()).toHaveLength(8000);
  fireEvent.click(screen.getByRole("button", { name: "모두 보기 (1024줄)" }));
  expect(body().length).toBeLessThanOrEqual(words.TAIL);
  expect(body().startsWith("x".repeat(1023))).toBe(true);
  expect(screen.getByText("앞부분은 끝난 뒤에 보입니다")).toBeInTheDocument();
  await chat.push(command(2, piece.repeat(64), { open: false }));
  expect(body()).toHaveLength(1024 * 1024);
  expect(screen.queryByText("앞부분은 끝난 뒤에 보입니다")).not.toBeInTheDocument();
});

test("one_piece_draws_one_row", async () => {
  const chat = await mount(answerRow(1), command(2, "r2"), answerRow(3), command(4, "r4"), command(5, "r5"));
  fireEvent.click(screen.getAllByRole("button", { name: /^\$ ls/ })[1]!);
  vi.mocked(words.rowName).mockClear();
  await chat.piece(4, 1, "!");
  expect(screen.getByRole("log").querySelector("[data-row='4']")).toHaveTextContent("r4!");
  expect(vi.mocked(words.rowName)).toHaveBeenCalledTimes(1);
});

test("a row is named, so that it can be gone through one by one", async () => {
  await mount(row(1, { kind: "user", text: "고쳐 줘" }), answerRow(2), requestRow(3));
  const names = screen.getAllByRole("article").map((each) => each.getAttribute("aria-label"));
  // The label of the tool that answers is not known here: its ID stands for it.
  expect(names).toEqual(["나", "claude", "승인 요청"]);
});

test("the user's own row is marked in a way Markdown cannot draw", async () => {
  await mount(row(1, { kind: "user", text: "네" }), openRow(2, "**나**\n\n네", 1));
  const [mine, theirs] = screen.getByRole("log").querySelectorAll("[data-row]");
  expect(mine).toHaveAttribute("data-user");
  expect(theirs).not.toHaveAttribute("data-user");
  // jsdom applies no module style sheet.
  const css = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "Chat.module.css"), "utf8");
  expect(css).toMatch(/\.row\[data-user\]\s*\{[^}]*background:[^}]*border-left:/);
});

describe("a command or a change that waits for the user's approval", () => {
  const command = (position: number, line = "pnpm test", over: Partial<TimelineItem> = {}) =>
    row(position, { kind: "command", command: line, output: output(), status: "running" }, { open: true, ...over });
  const change = (path: string) => ({ path, change: { type: "edit" as const }, diff: "", leftOut: 0 });
  const changes = (position: number, ...paths: string[]) =>
    row(position, { kind: "files", files: paths.map(change), more: 0, status: "running" }, { open: true });
  const asks = (position: number, ask: Partial<Extract<ChatAsk, { type: "permission" }>>, state?: RequestState) => {
    const item = requestRow(position, state);
    if (item.body.kind !== "request" || item.body.ask.type !== "permission") throw new Error("no approval");
    return { ...item, body: { ...item.body, ask: { ...item.body.ask, ...ask } } };
  };
  const asksFor = (position: number, subject: string, state?: RequestState) => asks(position, { subject }, state);
  const line = (position: number) => document.querySelector(`[data-row='${position}'] button`)!.textContent;
  const WAITS = "허락을 기다리는 중";

  test("says so until it is answered", async () => {
    const chat = await mount(command(1), asksFor(2, "pnpm test"));
    expect(line(1)).toContain(WAITS);
    expect(line(1)).not.toContain("실행 중");
    await chat.push(asksFor(2, "pnpm test", { type: "answered", answer: { type: "choice", choice: "allowOnce" } }));
    expect(line(1)).toContain("실행 중");
  });

  test("also a change of files", async () => {
    await mount(
      changes(1, "a.ts", "b.ts"),
      asks(2, { action: "files", subject: "", files: ["a.ts", "b.ts"].map(change) }),
    );
    expect(line(1)).toContain(WAITS);
  });

  test("two that are the same wait only when both are asked for", async () => {
    const chat = await mount(command(1), command(2), asksFor(3, "pnpm test"));
    // Which of the two it is, nobody can tell.
    expect([line(1), line(2)].join()).not.toContain(WAITS);
    await chat.push(asksFor(4, "pnpm test"));
    for (const position of [1, 2]) expect(line(position)).toContain(WAITS);
  });

  test.each<[string, TimelineItem, TimelineItem]>([
    ["another command is asked for", command(1), asksFor(2, "pnpm build")],
    ["the request is of another turn", command(1, "pnpm test", { turn: "before" }), asksFor(2, "pnpm test")],
    [
      "another file is asked for",
      changes(1, "a.ts"),
      asks(2, { action: "files", subject: "", files: [change("b.ts")] }),
    ],
    [
      "more than the command is asked for",
      command(1),
      asks(2, { action: "access", subject: "https a.test\npnpm test" }),
    ],
  ])("it is running while %s", async (_, item, request) => {
    await mount(item, request);
    expect(line(1)).toContain("실행 중");
  });
});
