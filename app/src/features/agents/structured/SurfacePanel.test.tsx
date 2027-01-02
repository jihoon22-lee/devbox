import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { answerRows, mountList, openRow, row, sizedList, timelinePage } from "../chat/testing";
import { draftOf, useDrafts } from "../detail/drafts";
import { StartWire } from "../start/start-wire";
import { chatTask, conversation } from "../test-fixtures";
import { CATALOG } from "./model";

const message = (components: unknown[]) =>
  JSON.stringify({
    version: "1.0",
    createSurface: {
      surfaceId: "results",
      catalogId: CATALOG.devbox,
      components,
      dataModel: { hidden: "DO_NOT_COPY", input: "원래 값" },
    },
  });
const answer = (raw: string) => "작업 요약\n```a2ui\n" + raw + "\n```";
const fixture = message([
  { id: "root", component: "Column", children: ["title", "text", "draft", "also", "button"] },
  { id: "title", component: "Title", text: "결과 확인" },
  { id: "text", component: "Text", text: "<script>danger()</script>" },
  { id: "draft", component: "TextField", label: "의견", value: { "@path": "/input" } },
  { id: "also", component: "CheckBox", label: "미선택 정보", value: true },
  {
    id: "button",
    component: "Button",
    child: "label",
    action: { event: { name: "review", context: { private: { "@path": "/hidden" } } } },
  },
  { id: "label", component: "Text", text: "검토 요청" },
]);
const setup = async (raw: string, partial = false) => {
  const wire = new StartWire();
  const task = { ...chatTask("a"), workdir: "/work" };
  const text = answer(raw);
  const item = row(1, { kind: "answer", text, questions: [] });
  Object.assign(wire.answers, {
    "agents.get": () => ({ result: task }),
    "secrets.mask": ({ text }: Record<string, unknown>) => ({
      result: { text: String(text).replace("SENSITIVE", "[가림]"), count: String(text).includes("SENSITIVE") ? 1 : 0 },
    }),
  });
  const chat = await mountList(timelinePage([partial ? openRow(1, text, 1) : item], 1), { wire });
  await act(async () => wire.reply("agents.conversation", conversation("a")));
  wire.answers["agents.conversation"] = () => ({ result: conversation("a") });
  if (partial) {
    expect(screen.queryByRole("button", { name: /구조화된 결과/ })).toBeNull();
    await chat.push(item);
  }
  const open = screen.getByRole("button", { name: "구조화된 결과 열기" });
  expect(wire.requests("secrets.mask")).toHaveLength(0);
  fireEvent.click(open);
  const dialog = within(await screen.findByRole("dialog", { name: "구조화된 결과" }));
  return { wire, dialog, chat };
};

beforeEach(() => {
  sizedList({ width: 800, height: 600, row: 100 });
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
});
afterEach(() => {
  cleanup();
  localStorage.clear();
});

test("only a finished answer can open a result and only the selected, masked reply reaches the original draft", async () => {
  const { wire, dialog, chat } = await setup(fixture, true);
  expect(await dialog.findByRole("heading", { name: "결과 확인" })).toBeInTheDocument();
  expect(dialog.getByText("<script>danger()</script>")).toBeInTheDocument();
  expect(document.querySelector("script")).toBeNull();
  expect(wire.requests("agents.get")).toHaveLength(0);
  await act(async () => useDrafts.getState().set("a", "편집 중"));
  fireEvent.change(dialog.getByRole("textbox", { name: "의견" }), { target: { value: "수정 SENSITIVE" } });
  fireEvent.click(dialog.getByRole("button", { name: /검토 요청.*미리 보기/ }));
  expect(await dialog.findByText(/수정 \[가림\]/)).toBeInTheDocument();
  expect(draftOf("a").text).toBe("편집 중");
  expect(JSON.stringify(wire.requests("secrets.mask"))).not.toContain("DO_NOT_COPY");
  fireEvent.click(dialog.getByRole("button", { name: "기존 초안 뒤에 추가" }));
  await waitFor(() => expect(draftOf("a").text).toContain("수정 [가림]"));
  expect(draftOf("a").text).toMatch(/^편집 중/);
  expect(draftOf("a").text).toContain("review");
  expect(draftOf("a").text).not.toMatch(/DO_NOT_COPY|SENSITIVE|미선택 정보|원래 값/);
  expect(wire.requests("agents.instruct")).toHaveLength(0);
  expect(chat.log()).toHaveTextContent("작업 요약");
});

test("the user can inspect invalid source verbatim and a missing embedded node disables all suggestions", async () => {
  const raw = message([{ id: "root", component: "Column", children: ["gone"] }]);
  const { wire, dialog } = await setup(raw);
  expect(await dialog.findByText(/원문으로 표시합니다/)).toBeInTheDocument();
  expect(dialog.getByText(raw)).toBeInTheDocument();
  expect(dialog.queryByRole("button", { name: /미리 보기/ })).toBeNull();
  expect(wire.requests("agents.get")).toHaveLength(0);
});

test("stale draft, connection and permission changes require a new preview", async () => {
  const { dialog, wire } = await setup(fixture);
  const preview = () => fireEvent.click(dialog.getByRole("button", { name: /검토 요청.*미리 보기/ }));
  preview();
  const first = await dialog.findByRole("button", { name: "대화 초안에 추가" });
  await act(async () => useDrafts.getState().set("a", "다른 창에서 쓴 글"));
  fireEvent.click(first);
  expect(await dialog.findByRole("alert")).toBeInTheDocument();
  expect(draftOf("a").text).toBe("다른 창에서 쓴 글");
  preview();
  const second = await dialog.findByRole("button", { name: "기존 초안 뒤에 추가" });
  wire.answers["agents.conversation"] = () => ({ result: conversation("a", { settingsVersion: 2 }) });
  fireEvent.click(second);
  await dialog.findByRole("alert");
  expect(draftOf("a").text).toBe("다른 창에서 쓴 글");
  preview();
  const third = await dialog.findByRole("button", { name: "기존 초안 뒤에 추가" });
  wire.client.welcomeCount++;
  fireEvent.click(third);
  await dialog.findByRole("alert");
  expect(draftOf("a").text).toBe("다른 창에서 쓴 글");
});

test("renders all result kinds as native controls and rejects references only when asked to open them", async () => {
  const components = [
    { id: "note", component: "Callout", text: "실행 전 확인", tone: "warning" },
    { id: "table", component: "Table", columns: ["작업", "건수"], rows: [["읽기", "4"]] },
    { id: "progress", component: "Progress", label: "진행률", value: 3, max: 5 },
    { id: "checks", component: "Checks", items: [{ label: "화면 시험", status: "blocked" }] },
    { id: "todo", component: "Checklist", items: [{ label: "배포 파일", checked: false }] },
    {
      id: "compare",
      component: "Comparison",
      leftLabel: "이전",
      rightLabel: "지금",
      rows: [{ criterion: "검사", left: "없음", right: "있음", winner: "right" }],
    },
    {
      id: "select",
      component: "Choice",
      label: "도구",
      options: [
        { label: "첫째", value: "A" },
        { label: "둘째", value: "B" },
      ],
      value: ["A"],
    },
    { id: "ref", component: "Reference", target: "run", value: "missing" },
  ];
  const raw = message([{ id: "root", component: "Column", children: components.map((x) => x.id) }, ...components]);
  const { wire, dialog } = await setup(raw);
  expect(dialog.getByRole("progressbar")).toHaveAttribute("value", "3");
  expect(dialog.getAllByRole("table")).toHaveLength(2);
  expect(dialog.getByText("진행 불가")).toBeInTheDocument();
  expect(dialog.getByText("미완료")).toBeInTheDocument();
  expect(dialog.getByRole("radio", { name: "첫째" })).toBeChecked();
  expect(dialog.getByRole("button", { name: "선택한 값 미리 보기" })).toBeDisabled();
  fireEvent.click(dialog.getByRole("radio", { name: "둘째" }));
  expect(dialog.getByRole("button", { name: "선택한 값 미리 보기" })).toBeEnabled();
  fireEvent.click(dialog.getByRole("checkbox", { name: "도구 초안에 포함" }));
  expect(dialog.getByRole("button", { name: "선택한 값 미리 보기" })).toBeDisabled();
  expect(wire.requests("runtime.get")).toHaveLength(0);
  wire.answers["runtime.get"] = () => ({ result: { run: { id: "replacement" } } });
  fireEvent.click(dialog.getByRole("button", { name: /실행 열기/ }));
  fireEvent.click(dialog.getByRole("button", { name: "입력 버리고 이동" }));
  expect(await dialog.findByText(/원문으로 표시합니다/)).toBeInTheDocument();
  expect(dialog.getByText(raw)).toBeInTheDocument();
  expect(wire.requests("runtime.get").map((x) => x.params)).toEqual([{ runId: "missing" }]);
});

test("offers the viewer on a completed tool output, never on partial or truncated output", async () => {
  const tool = (at: number, leftOut: number, open: boolean) =>
    row(
      at,
      { kind: "tool", name: "report", input: "{}", output: { text: fixture, leftOut }, status: "done" },
      { open },
    );
  await mountList(timelinePage([tool(1, 2, false), tool(2, 0, true), tool(3, 0, false)], 1));
  expect(screen.getAllByRole("button", { name: "구조화된 결과 열기" })).toHaveLength(1);
  expect(screen.getByRole("button", { name: "구조화된 결과 열기" }).closest("article")).toHaveAttribute(
    "data-row",
    "3",
  );
});

test("editing is independent of row virtualization and modal keystrokes never move the list", async () => {
  const { chat, dialog } = await setup(fixture);
  const field = dialog.getByRole("textbox", { name: "의견" });
  fireEvent.change(field, { target: { value: "창이 사라지지 않아야 합니다" } });
  fireEvent.keyDown(dialog.getByRole("button", { name: "선택한 값 미리 보기" }), { key: "End" });
  await chat.push(...answerRows(2, 100));
  await chat.scrollTo(9100);
  await waitFor(() => expect(chat.drawn()).not.toContain(1));
  expect(screen.getByRole("textbox", { name: "의견" })).toHaveValue("창이 사라지지 않아야 합니다");
  expect(draftOf("a").text).toBe("");
});

test("an invalid reference shows raw data without discarding edits, and only a confirmed exit loses the fields", async () => {
  const { dialog, wire } = await setup(
    message([
      { id: "root", component: "Column", children: ["text", "ref"] },
      { id: "text", component: "TextField", label: "이름", value: "" },
      { id: "ref", component: "Reference", target: "task", value: "gone" },
    ]),
  );
  fireEvent.change(dialog.getByRole("textbox", { name: "이름" }), { target: { value: "내 입력" } });
  wire.answers["agents.get"] = () => ({ error: { code: "agents.not_found" } });
  fireEvent.click(dialog.getByRole("button", { name: /작업 열기/ }));
  expect(wire.requests("agents.get")).toHaveLength(0);
  fireEvent.click(dialog.getByRole("button", { name: "입력 버리고 이동" }));
  await dialog.findByText(/원문으로 표시합니다/);
  fireEvent.click(dialog.getByRole("button", { name: "입력으로 돌아가기" }));
  expect(dialog.getByRole("textbox", { name: "이름" })).toHaveValue("내 입력");
  fireEvent.click(dialog.getByRole("button", { name: "닫기" }));
  fireEvent.click(dialog.getByRole("button", { name: "계속 입력" }));
  expect(dialog.getByRole("textbox", { name: "이름" })).toHaveValue("내 입력");
  fireEvent.click(dialog.getByRole("button", { name: "닫기" }));
  fireEvent.click(dialog.getByRole("button", { name: "입력 버리고 닫기" }));
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("the same visible representation is previewed and stored after masking raw field values before JSON encoding", async () => {
  const { dialog, wire } = await setup(fixture);
  const tricky = 'ab\\"cd';
  wire.answers["secrets.mask"] = ({ text }) => ({
    result: { text: String(text).replace(tricky, "[가림]"), count: String(text).includes(tricky) ? 1 : 0 },
  });
  fireEvent.change(dialog.getByRole("textbox", { name: "의견" }), {
    target: { value: tricky + "끝\u200b\u3164\u202e" },
  });
  fireEvent.click(dialog.getByRole("button", { name: "선택한 값 미리 보기" }));
  const add = await dialog.findByRole("button", { name: "대화 초안에 추가" });
  const pre = dialog.getByRole("region", { name: "초안 미리 보기" }).querySelector("pre")!.textContent!;
  expect(pre).toContain("[가림]끝\\u200b\\u3164\\u202e");
  expect(pre).not.toMatch(/[\u200b\u3164\u202e]/);
  fireEvent.click(add);
  await waitFor(() => expect(draftOf("a").text).toBe(pre));
});
