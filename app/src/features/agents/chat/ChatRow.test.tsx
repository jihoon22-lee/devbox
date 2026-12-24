import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { cleanup, screen, within } from "@testing-library/react";
import type { ChatItemBody, ItemStatus, RequestState, TimelineItem } from "../../../rpc/gen/rpc";
import * as words from "./chatText";
import { answerRow, mountList, openRow, requestRow, row, sizedList, timelinePage } from "./testing";

vi.mock("./chatText", async (original) => {
  const actual = await original<typeof words>();
  return { ...actual, openTail: vi.fn(actual.openTail), rowName: vi.fn(actual.rowName) };
});

beforeEach(() => void sizedList({ width: 800, height: 600, row: 100 }));
afterEach(() => {
  cleanup();
  localStorage.clear();
});

const output = (text = "", leftOut = 0) => ({ text, leftOut });
const mount = (...items: TimelineItem[]) => mountList(timelinePage(items, 1));
const shown = (body: ChatItemBody) => mount(row(1, body));
const text = () => screen.getByRole("log").textContent ?? "";
const summary = (name: string) => screen.getByText(name, { selector: "summary" }).closest("details")!;

test("a user's instruction is named 나", async () => {
  await shown({ kind: "user", text: "고쳐 줘\n지금" });
  expect(screen.getByText("나")).toBeInTheDocument();
  expect(text()).toContain("고쳐 줘\n지금");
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

test("thinking is folded and a plan is unfolded", async () => {
  await mount(row(1, { kind: "thinking", text: "살펴본다" }), row(2, { kind: "plan", text: "1. 고친다" }));
  expect(summary("생각")).not.toHaveAttribute("open");
  expect(summary("계획")).toHaveAttribute("open");
  expect(summary("생각")).toHaveTextContent("살펴본다");
  expect(within(summary("계획")).getByRole("listitem")).toHaveTextContent("고친다");
});

test("answers, thinking and plans are Markdown, the user's words are characters", async () => {
  const long = `${"긴 줄\n\n".repeat(20_000)}**끝**`;
  await mount(
    row(1, { kind: "user", text: "**그대로**" }),
    row(2, { kind: "thinking", text: "**생각**" }),
    row(3, { kind: "plan", text: "첫 줄\n둘째 줄" }),
    row(4, { kind: "answer", text: long, questions: [] }, { open: true }),
  );
  expect(screen.getByText("**그대로**")).toBeInTheDocument();
  expect(screen.getByText("생각", { selector: "strong" })).toBeInTheDocument();
  expect(screen.getByText(/첫 줄/, { selector: "p" }).textContent).toBe("첫 줄\n둘째 줄");
  // An open answer is drawn whole.
  expect(screen.getByText("끝", { selector: "strong" })).toBeInTheDocument();
  expect(screen.queryByText("앞부분은 끝난 뒤에 보입니다")).not.toBeInTheDocument();
});

test("a command shows its folder, state, failing code and folded output", async () => {
  await shown({
    kind: "command",
    command: "pnpm test",
    folder: "/other",
    output: output("1 failed", 3000),
    exitCode: 1,
    status: "failed",
  });
  expect(screen.getByText("$ pnpm test")).toBeInTheDocument();
  expect(text()).toContain("/other");
  expect(screen.getByText("실패")).toBeInTheDocument();
  expect(screen.getByText("종료 코드 1")).toBeInTheDocument();
  expect(summary("출력")).not.toHaveAttribute("open");
  expect(summary("출력")).toHaveTextContent("1 failed");
  expect(text()).toContain("가운데 3KB를 줄였습니다");
});

test("a command in the task's folder that ended well names neither", async () => {
  await shown({ kind: "command", command: "ls", folder: "/work", output: output(), exitCode: 0, status: "done" });
  expect(text()).not.toContain("/work");
  expect(text()).not.toContain("종료 코드");
  expect(screen.queryByText("출력", { selector: "summary" })).not.toBeInTheDocument();
});

test("files show what becomes of each, its change and the ones left out", async () => {
  const file = (path: string, change: "add" | "write") => ({ path, change: { type: change }, diff: "+x", leftOut: 0 });
  await shown({
    kind: "files",
    files: [
      file("a.ts", "add"),
      file("b.ts", "write"),
      { path: "c.ts", change: { type: "move", to: "d.ts" }, diff: "", leftOut: 0 },
    ],
    more: 2,
    status: "done",
  });
  for (const line of ["추가 a.ts", "쓰기 b.ts", "이동 → d.ts c.ts", "외 2개", "완료"]) expect(text()).toContain(line);
  const folded = screen.getAllByText("변경 내용", { selector: "summary" });
  expect(folded).toHaveLength(2);
  expect(folded[0]?.closest("details")).not.toHaveAttribute("open");
});

test("a tool shows its server, state, input and output", async () => {
  await mount(
    row(1, { kind: "tool", server: "devbox", name: "logs", input: "{}", output: output("줄"), status: "refused" }),
    row(2, { kind: "tool", name: "search", input: "q", output: output(), status: "stopped" }),
  );
  expect(screen.getByText("devbox · logs")).toBeInTheDocument();
  expect(screen.getByText("search")).toBeInTheDocument();
  expect(screen.getByText("거절됨")).toBeInTheDocument();
  expect(screen.getByText("중단됨")).toBeInTheDocument();
  expect(screen.getAllByText("입력", { selector: "summary" })[0]?.closest("details")).toHaveTextContent("{}");
  expect(summary("출력")).toHaveTextContent("줄");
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

test("a preparation shows its state, code and unfolded output", async () => {
  await shown({ kind: "preparation", output: output("installing"), exitCode: 0, status: "done" });
  expect(screen.getByText("준비 명령")).toBeInTheDocument();
  expect(screen.getByText("완료")).toBeInTheDocument();
  expect(screen.getByText("종료 코드 0")).toBeInTheDocument();
  expect(summary("출력")).toHaveAttribute("open");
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
  expect(text()).toContain(hostile);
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
  const piece = `${"x".repeat(1023)}\n`.repeat(16);
  vi.mocked(words.rowName).mockClear();
  for (let part = 1; part <= 64; part++) await chat.piece(2, part, piece);
  expect(draws().length).toBeGreaterThan(0);
  expect(draws().length).toBeLessThanOrEqual(64);
  expect(draws()).not.toContain("notice");
  const body = () =>
    (screen.getByRole("log").querySelector("[data-row='2'] details > div:last-child")?.textContent ?? "").replace(
      "앞부분은 끝난 뒤에 보입니다",
      "",
    );
  expect(body().length).toBeLessThanOrEqual(words.TAIL);
  expect(body().startsWith("x".repeat(1023))).toBe(true);
  expect(screen.getByText("앞부분은 끝난 뒤에 보입니다")).toBeInTheDocument();
  await chat.push(command(2, piece.repeat(64), { open: false }));
  expect(body()).toHaveLength(1024 * 1024);
  expect(screen.queryByText("앞부분은 끝난 뒤에 보입니다")).not.toBeInTheDocument();
});

test("one_piece_draws_one_row", async () => {
  const chat = await mount(answerRow(1), command(2, "r2"), answerRow(3), command(4, "r4"), command(5, "r5"));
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
