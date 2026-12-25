import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { ChatFile, ChatItemBody, ItemStatus, TimelineItem } from "../../../../rpc/gen/rpc";
import { openTarget } from "../../../../workbench/open";
import { ItemView } from "../ItemView";
import { OpenedContext } from "../opened";
import { inside, type TaskFiles, TaskFilesContext } from "../taskFiles";
import { row } from "../testing";
import { ChatDiff } from "./ChatDiff";

vi.mock("../../../../workbench/open", () => ({ openTarget: vi.fn(() => true) }));

const WORK = "/w/app";
const files = (over: Partial<TaskFiles> = {}): TaskFiles => ({
  inside: (path) => inside(WORK, path),
  open: vi.fn(),
  ...over,
});
let opened: Map<string, unknown>;
beforeEach(() => {
  opened = new Map();
  vi.mocked(openTarget).mockClear();
  window.history.replaceState(null, "", "/");
});
afterEach(cleanup);

const tree = (body: ChatItemBody, given: TaskFiles, over: Partial<TimelineItem>) => (
  <OpenedContext.Provider value={opened}>
    <TaskFilesContext.Provider value={given}>
      <ItemView item={row(1, body, over)} workdir={WORK} asks={false} awaits={false} />
    </TaskFilesContext.Provider>
  </OpenedContext.Provider>
);
function draw(body: ChatItemBody, given = files(), over: Partial<TimelineItem> = {}) {
  const view = render(tree(body, given, over));
  const again = (next: ChatItemBody, change: Partial<TimelineItem> = {}) => view.rerender(tree(next, given, change));
  return { ...view, again, text: () => view.container.textContent ?? "" };
}
/** The folded lines, from the outside in. */
const heads = () => screen.queryAllByRole("button").filter((each) => each.hasAttribute("aria-expanded"));
const head = () => heads()[0]!;
const press = () => fireEvent.click(head());
const words = (el: Element) => (el.textContent ?? "").replace(/\s+/g, " ").trim();

const out = (text = "", leftOut = 0) => ({ text, leftOut });
const file = (path: string, diff = "", over: Partial<ChatFile> = {}): ChatFile => ({
  path,
  change: { type: "edit" },
  diff,
  leftOut: 0,
  ...over,
});
const command = (over: Partial<Extract<ChatItemBody, { kind: "command" }>> = {}): ChatItemBody => ({
  kind: "command",
  command: "ls",
  output: out(),
  exitCode: 0,
  status: "done",
  ...over,
});
const tool = (over: Partial<Extract<ChatItemBody, { kind: "tool" }>> = {}): ChatItemBody => ({
  kind: "tool",
  name: "Read",
  input: "{}",
  output: out(),
  status: "done",
  ...over,
});
const changes = (list: ChatFile[], status: ItemStatus = "done", more = 0): ChatItemBody => ({
  kind: "files",
  files: list,
  more,
  status,
});
const lines = (count: number, mark = "") => Array.from({ length: count }, (_, i) => `${mark}${i + 1}`).join("\n");

describe("the folded line", () => {
  test.each<[string, ChatItemBody, string]>([
    ["a command of a shell", command({ command: "/bin/bash -lc 'touch a.txt'" }), "$ touch a.txt ✓완료"],
    ["one that cannot be unquoted", command({ command: "bash -lc 'touch" }), "$ bash -lc 'touch ✓완료"],
    ["a command of two lines", command({ command: "a\nb", status: "running" }), "$ a … 실행 중"],
    ["a command that failed", command({ exitCode: 1, status: "failed" }), "$ ls 실패 종료 코드 1"],
    ["a refused command", command({ exitCode: undefined, status: "refused" }), "$ ls 거절됨"],
    ["a tool of a server", tool({ server: "devbox", name: "logs", input: '{"runId":"r1"}' }), "devbox · logs r1 ✓완료"],
    ["a tool without a subject", tool({ status: "stopped" }), "Read 중단됨"],
    ["a search", tool({ name: "Grep", input: '{"path":"/w/app","pattern":"foo"}' }), "Grep foo ✓완료"],
    ["a search in the web", tool({ name: "webSearch", input: "rust" }), "웹 검색 rust ✓완료"],
    ["one that has not said what it looks for", tool({ name: "webSearch", input: "" }), "웹 검색 ✓완료"],
    ["a picture", tool({ name: "imageGeneration", input: "고양이\n둘째" }), "이미지 만들기 고양이 … ✓완료"],
    ["another agent", tool({ name: "spawnAgent", input: "테스트를 고쳐 줘" }), "spawnAgent 테스트를 고쳐 줘 ✓완료"],
    ["another server's tool of that name", tool({ server: "x", name: "webSearch" }), "x · webSearch ✓완료"],
    ["a change", changes([file("/w/app/src/a.ts", "@@ -1 +1,2 @@\n-a\n+b\n+c\n")]), "수정 src/a.ts +2 −1 ✓완료"],
    [
      "a file that moves",
      changes([file("a.ts", "", { change: { type: "move", to: "/w/app/b.ts" } })]),
      "이동 → b.ts a.ts ✓완료",
    ],
    ["a change that was cut", changes([file("a.ts", "-a\n+b", { leftOut: 9 })]), "수정 a.ts ✓완료"],
    ["a change that has not come", changes([file("a.ts")], "running"), "수정 a.ts 실행 중"],
    ["several files", changes([file("a.ts", "+a"), file("b.ts", "-b")], "done"), "파일 2개 a.ts +1 −1 ✓완료"],
    ["more files than are held", changes([file("a.ts", "+a"), file("b.ts", "-b")], "done", 3), "파일 5개 a.ts ✓완료"],
    ["thinking", { kind: "thinking", text: "\n살펴본다\n둘째" }, "생각 살펴본다 …"],
    ["a preparation", { kind: "preparation", output: out("x"), status: "running" }, "준비 명령 실행 중"],
  ])("%s", (_, body, line) => {
    draw(body);
    expect(head()).toHaveAttribute("aria-expanded", "false");
    expect(words(head())).toBe(line);
  });

  test("a path is short in the line and whole in its title", () => {
    draw(changes([file("/w/app/src/a.ts", "+a")]));
    expect(within(head()).getByTitle("/w/app/src/a.ts")).toHaveTextContent("src/a.ts");
    cleanup();
    draw(tool({ input: '{"file_path":"/w/app/src/a.ts"}' }));
    expect(within(head()).getByTitle("/w/app/src/a.ts")).toHaveTextContent("src/a.ts");
    cleanup();
    draw(tool({ input: '{"file_path":"/elsewhere/a.ts"}' }));
    expect(head()).toHaveTextContent("Read /elsewhere/a.ts");
  });

  test("완료 is said to a screen reader only", () => {
    draw(command());
    expect(screen.getByText("✓")).toHaveAttribute("aria-hidden", "true");
    expect(screen.getByText("완료").className).toMatch(/spoken/);
    expect(head()).toHaveAccessibleName("$ ls 완료");
  });

  test("what a tool says to its own command is open and Markdown", () => {
    draw(tool({ name: "/context", input: "", output: out("# 문맥\n\n**12%**") }));
    expect(head()).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("heading", { level: 3 })).toHaveTextContent("문맥");
    expect(screen.getByText("12%").tagName).toBe("STRONG");
  });

  test("thinking without a text is drawn only while it is open", () => {
    const view = draw({ kind: "thinking", text: "" }, files(), { open: true });
    expect(head()).toHaveTextContent("생각");
    view.again({ kind: "thinking", text: "" });
    expect(screen.queryAllByRole("button")).toHaveLength(0);
    expect(view.container).toBeEmptyDOMElement();
  });

  test("a turn that the tool began has a heading", () => {
    draw({ kind: "notice", level: "info", code: "startedByTool", text: "" });
    expect(screen.getByRole("heading", { level: 3 })).toHaveTextContent("도구가 스스로 시작함");
  });
});

describe("what is under the line", () => {
  test("nothing of it is in the DOM while it is folded", () => {
    const view = draw(command({ command: "ls -l", output: out("비밀"), exitCode: 1, status: "failed" }));
    expect(view.text()).not.toContain("비밀");
    press();
    expect(view.text()).toContain("비밀");
    press();
    expect(view.text()).not.toContain("비밀");
  });

  test("a command: all of it as it is written, its folder when it is another, its output", async () => {
    const writeText = vi.fn(() => Promise.resolve());
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    const whole = "/bin/bash -lc 'touch a.txt\nls'";
    const view = draw(command({ command: whole, folder: "/w/other", output: out("하나\n둘") }));
    press();
    expect(view.text()).toContain(whole);
    expect(view.text()).toContain("/w/other");
    expect(view.text()).toContain("하나\n둘");
    fireEvent.click(screen.getAllByRole("button", { name: "복사" })[0]!);
    expect(writeText).toHaveBeenLastCalledWith(whole);
    expect(await screen.findByRole("button", { name: "복사했습니다" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "복사" }));
    expect(writeText).toHaveBeenLastCalledWith("하나\n둘");
    await screen.findAllByRole("button", { name: "복사했습니다" });
    vi.unstubAllGlobals();
    cleanup();
    draw(command({ folder: WORK }));
    expect(screen.queryByText(WORK)).not.toBeInTheDocument();
    expect(screen.getByText("출력이 없습니다")).toBeInTheDocument();
  });

  test("an output shows its last 40 lines, then all of them", () => {
    const view = draw(command({ output: out(lines(41)) }));
    press();
    const shown = () => screen.getByText(/41$/, { selector: "div" }).textContent;
    expect(shown()).toBe(lines(41).slice(2));
    const more = screen.getByRole("button", { name: "모두 보기 (41줄)" });
    expect(more).toHaveAttribute("data-more");
    // For a copy: the button says it on the screen.
    expect(screen.getByText("마지막 40줄만 보입니다 · 나머지 1줄")).not.toBeVisible();
    fireEvent.click(more);
    expect(screen.queryByText(/줄만 보입니다/)).not.toBeInTheDocument();
    expect(shown()).toBe(lines(41));
    expect(screen.queryByRole("button", { name: /모두 보기/ })).not.toBeInTheDocument();
    // Taken off the screen and drawn again it is as the reader left it.
    view.unmount();
    draw(command({ output: out(lines(41)) }));
    expect(shown()).toBe(lines(41));
  });

  test("an output that was cut says so", () => {
    const view = draw(command({ output: out("끝", 2048) }));
    press();
    expect(view.text()).toContain("가운데 2KB를 줄였습니다");
  });

  test("a tool: its input with breaks between, its output", () => {
    const view = draw(tool({ input: '{"n":12345678901234567890}', output: out("답") }));
    press();
    expect(view.text()).toContain('{\n  "n": 12345678901234567890\n}');
    expect(view.text()).toContain("답");
  });

  test("a failure does not unfold itself, a preparation that failed does", () => {
    const view = draw(command({ status: "running", exitCode: undefined }), files(), { open: true });
    view.again(command({ status: "failed", exitCode: 1 }));
    expect(head()).toHaveAttribute("aria-expanded", "false");
    cleanup();
    const preparing = draw({ kind: "preparation", output: out("npm"), status: "running" });
    expect(head()).toHaveAttribute("aria-expanded", "false");
    preparing.again({ kind: "preparation", output: out("npm ERR!"), exitCode: 1, status: "failed" });
    expect(head()).toHaveAttribute("aria-expanded", "true");
    expect(head()).toHaveTextContent("종료 코드 1");
    expect(preparing.text()).toContain("npm ERR!");
  });

  test("a file: the way to it, to its change, and what changed", () => {
    const review = vi.fn();
    const given = files({ review });
    const view = draw(changes([file("/w/app/src/a.ts", "@@ -1 +1 @@\n-one\n+ONE\n")]), given);
    press();
    fireEvent.click(screen.getByRole("button", { name: "/w/app/src/a.ts" }));
    expect(given.open).toHaveBeenCalledWith("src/a.ts");
    fireEvent.click(screen.getByRole("button", { name: "변경 보기" }));
    expect(review).toHaveBeenCalledWith("src/a.ts");
    expect(view.text()).toContain("ONE");
    // Nothing but the fold and the two ways: a line number is no button here.
    expect(screen.getAllByRole("button")).toHaveLength(3);
  });

  test("a file outside the work folder is a text that can be copied", async () => {
    const writeText = vi.fn(() => Promise.resolve());
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    draw(changes([file("/etc/hosts\nls", "+a")]), files({ review: vi.fn() }));
    press();
    expect(screen.queryByRole("button", { name: /^\/etc/ })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "변경 보기" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "경로 복사" }));
    expect(writeText).toHaveBeenCalledWith("/etc/hosts\\u{a}ls");
    await screen.findByRole("button", { name: "복사했습니다" });
    vi.unstubAllGlobals();
  });

  test("a file that was deleted cannot be opened, one that moved is opened where it is now", () => {
    draw(changes([file("a.ts", "-a", { change: { type: "delete" } })]));
    press();
    expect(screen.getAllByRole("button")).toEqual([head()]);
    cleanup();
    opened.clear();
    const given = files();
    draw(changes([file("a.ts", "", { change: { type: "move", to: "src/b.ts" } })]), given);
    press();
    expect(screen.queryByRole("button", { name: "a.ts" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "src/b.ts" }));
    expect(given.open).toHaveBeenCalledWith("src/b.ts");
  });

  test("several files are a line each, and fold one by one", () => {
    const view = draw(changes([file("a.ts", "+alpha"), file("b.ts", "+beta")], "done", 2));
    press();
    expect(heads().map(words)).toEqual(["파일 4개 a.ts ✓완료", "수정 a.ts +1 −0 ✓완료", "수정 b.ts +1 −0 ✓완료"]);
    expect(view.text()).toContain("외 2개");
    fireEvent.click(heads()[2]!);
    expect(view.text()).toContain("beta");
    expect(view.text()).not.toContain("alpha");
  });

  test("a file that is read stays open when the tool changes another one", () => {
    const view = draw(changes([file("a.ts", "+alpha")], "running"), files(), { open: true });
    press();
    view.again(changes([file("a.ts", "+alpha"), file("b.ts", "+beta")], "running"), { open: true });
    expect(heads().map((each) => each.getAttribute("aria-expanded"))).toEqual(["true", "true", "false"]);
    expect(view.text()).toContain("alpha");
    press();
    expect(heads()).toHaveLength(1);
    cleanup();
    opened.clear();
    const folded = draw(changes([file("a.ts", "+alpha")], "running"), files(), { open: true });
    folded.again(changes([file("a.ts", "+alpha"), file("b.ts", "+beta")], "running"), { open: true });
    expect(head()).toHaveAttribute("aria-expanded", "false");
  });

  test("[모두 보기] leaves its focus to the row", () => {
    for (const body of [command({ output: out(lines(41)) }), changes([file("a.ts", lines(41, "+"))])]) {
      opened.clear();
      render(
        <article data-row="1" tabIndex={-1}>
          {tree(body, files(), {})}
        </article>,
      );
      press();
      const more = screen.getByRole("button", { name: "모두 보기 (41줄)" });
      more.focus();
      fireEvent.click(more);
      expect(more).not.toBeInTheDocument();
      expect(screen.getByRole("article")).toHaveFocus();
      cleanup();
    }
  });

  test.each([
    ["a code block", `\`\`\`\n${lines(41)}\n\`\`\``, ["모두 보기 (41줄)"]],
    ["a table", `| a |\n|---|\n${lines(2300, "| ")}\n`, ["2,000줄 더 보기", "모두 보기"]],
  ])("[모두 보기] of %s leaves its focus to the row", (_, text, presses) => {
    render(
      <article data-row="1" tabIndex={-1}>
        {tree({ kind: "answer", text, questions: [] }, files(), {})}
      </article>,
    );
    for (const name of presses) {
      const more = screen.getByRole("button", { name });
      more.focus();
      fireEvent.click(more);
      // It is there as long as there is more to show.
      expect(name === presses.at(-1) ? screen.getByRole("article") : more).toHaveFocus();
    }
    expect(screen.queryByRole("button", { name: /보기/ })).not.toBeInTheDocument();
  });

  test("a row that is taken off and drawn again is still open", () => {
    const view = draw(changes([file("a.ts", "+a"), file("b.ts", "+b")]));
    press();
    fireEvent.click(heads()[1]!);
    view.unmount();
    draw(changes([file("a.ts", "+a"), file("b.ts", "+b")]));
    expect(heads().map((each) => each.getAttribute("aria-expanded"))).toEqual(["true", "true", "false"]);
  });
});

test("[실행 보기] opens the run of a check, and is not in a popout", () => {
  const check = tool({ name: "mcp__devbox__devbox_run_task", output: out('{"id":"r1"}') });
  draw(check);
  const button = screen.getByRole("button", { name: "실행 보기" });
  // Beside the fold, not in its button.
  expect(head()).not.toContainElement(button);
  fireEvent.click(button);
  expect(openTarget).toHaveBeenCalledWith({ kind: "run", id: "r1" }, { place: "preview" });
  expect(head()).toHaveAttribute("aria-expanded", "false");
  cleanup();
  window.history.replaceState(null, "", "/popout/agent/a");
  draw(check);
  expect(screen.queryByRole("button", { name: "실행 보기" })).not.toBeInTheDocument();
});

describe("ChatDiff", () => {
  const change = (diff: string, over: Partial<ChatFile> = {}) =>
    render(<ChatDiff file={file("a.ts", diff, over)} keep="1:files:0" />);
  const drawn = (view: { container: HTMLElement }) =>
    [...view.container.querySelectorAll("[data-kind='add'], [data-kind='del'], [data-kind='ctx']")].map(
      (each) => each.textContent,
    );
  const numbered = (view: { container: HTMLElement }) =>
    view.container.querySelectorAll("[class*='number']").length > 0;

  test("a change with numbers shows them", () => {
    const view = change("@@ -1 +1 @@\n-one\n+ONE\n\\ No newline at end of file\n");
    expect(numbered(view)).toBe(true);
    expect(drawn(view)).toEqual(["1−one", "1+ONE"]);
    expect(view.container).toHaveTextContent("No newline at end of file");
  });

  test.each([
    ["a place without lines", "@@ -1 +1 @@"],
    ["a place without lines before another", "@@ -0,0 +0,0 @@ x\n@@ -1 +1 @@\n-a\n+b"],
    ["a place without numbers", "@@ x\n@@ -1 +1 @@\n-a\n+b"],
    ["a word of Git's before any line", "\\ x\n@@ -1 +1 @@\n-a\n+b"],
  ])("no line is left out: %s", (_name, diff) => {
    const { container } = change(`${diff}\n`);
    expect([...container.querySelectorAll("[data-kind]")].map((each) => each.textContent)).toEqual(diff.split("\n"));
  });

  test("a_change_that_cannot_be_read_is_shown_raw", () => {
    const cases: [string, string[]][] = [
      ["-b\n-c\n+B\n+C\n+C2\n", ["-b", "-c", "+B", "+C", "+C2"]],
      ["@@\n-two\n+TWO\n", ["-two", "+TWO"]],
      ["@@ -1 +1 @@\n-a\n+b\n+c\n+d\n", ["-a", "+b", "+c", "+d"]],
      // A line that the parser takes for the head of a file.
      ["@@ -1 +1 @@\n-a\n+b\n--- x\n", ["-a", "+b", "--- x"]],
    ];
    for (const [diff, expected] of cases) {
      const view = change(diff);
      expect(drawn(view)).toEqual(expected);
      expect(numbered(view)).toBe(false);
      view.unmount();
    }
    for (const long of [lines(6000, "+"), `@@ -0,0 +1,6000 @@\n${lines(6000, "+")}`]) {
      const view = render(
        <OpenedContext.Provider value={new Map()}>
          <ChatDiff file={file("a.ts", long)} keep="2:files:0" />
        </OpenedContext.Provider>,
      );
      expect(drawn(view)).toHaveLength(40);
      const more = screen.getByRole("button", { name: "모두 보기 (6000줄)" });
      expect(more).toHaveAttribute("data-more");
      expect(screen.getByText("처음 40줄만 보입니다 · 나머지 5,960줄")).not.toBeVisible();
      fireEvent.click(more);
      expect(screen.queryByText(/줄만 보입니다/)).not.toBeInTheDocument();
      expect(drawn(view)).toHaveLength(6000);
      expect(view.container.querySelectorAll("[data-group]")).toHaveLength(120);
      expect(view.container).not.toHaveTextContent("줄까지만");
      view.unmount();
    }
  });

  test("a change without a line of the file is shown as it is written", () => {
    for (const diff of ["@@ -1 +1 @@", "\\ No newline at end of file"]) {
      const view = change(`${diff}\n`);
      expect(view.container).toHaveTextContent(diff);
      view.unmount();
    }
  });

  test("a change that was cut has no numbers and says so", () => {
    const view = change("@@ -1 +1 @@\n-one\n+ONE\n", { leftOut: 2048 });
    expect(numbered(view)).toBe(false);
    expect(drawn(view)).toEqual(["-one", "+ONE"]);
    expect(view.container).toHaveTextContent("가운데 2KB를 줄였습니다");
  });

  test("a change without a text says what that means", () => {
    const said = (over: Partial<ChatFile>) => {
      const view = change("", over);
      const text = view.container.textContent;
      view.unmount();
      return text;
    };
    expect(said({ change: { type: "add" } })).toBe("빈 파일입니다");
    expect(said({ change: { type: "write" } })).toBe("빈 파일입니다");
    expect(said({ change: { type: "delete" } })).toBe("");
    expect(said({ change: { type: "move", to: "b" } })).toBe("");
    expect(said({ change: { type: "edit" } })).toBe("변경 내용을 받지 못했습니다");
    // Taken out whole: neither empty nor missing.
    expect(said({ change: { type: "add" }, leftOut: 1024 })).toBe("가운데 1KB를 줄였습니다");
  });

  test("one that has not come yet is not called missing", () => {
    const view = draw(changes([file("a.ts")], "running"), files(), { open: true });
    press();
    expect(view.text()).not.toContain("받지 못했습니다");
    view.again(changes([file("a.ts")]));
    expect(view.text()).toContain("변경 내용을 받지 못했습니다");
  });

  test("a card decides how many lines are drawn, and what is missing is said", () => {
    const view = render(<ChatDiff file={file("a.ts", lines(60, "+"))} keep="3:files:0" lines={50} wrap />);
    expect(drawn(view)).toHaveLength(50);
    expect(screen.queryByRole("button")).not.toBeInTheDocument();
    expect(view.container).toHaveTextContent("변경 내용이 길어 50줄까지만 표시합니다.");
  });
});
