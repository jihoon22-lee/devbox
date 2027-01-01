import { convert } from "./catalog";
import { CATALOG } from "./model";

const { basic, devbox, browser, ez } = CATALOG;
const block = (catalog: string, component: string, props: Record<string, unknown>) =>
  convert(catalog, { id: "root", component, ...props });

test("the basic subset is typed and strips the action payload from the display model", () => {
  expect(block(basic, "Column", { children: ["시작", "button"], align: "center" })).toEqual({
    kind: "column",
    children: ["시작", "button"],
  });
  expect(block(basic, "Text", { text: "plain" })).toEqual({ kind: "text", variant: "body", text: "plain" });
  expect(block(basic, "Text", { text: "heading", variant: "h2" })).toBeNull();
  expect(
    block(basic, "Button", {
      child: "send",
      variant: "primary",
      action: { event: { name: "submit", context: { hidden: "do not send", flags: [true, false] } } },
    }),
  ).toEqual({ kind: "button", child: "send", event: "submit" });
  expect(block(basic, "CheckBox", { label: "확인", value: false })).toEqual({
    kind: "checkbox",
    label: "확인",
    value: false,
  });
  expect(block(basic, "TextField", { label: "메모", value: "", variant: "longText" })).toEqual({
    kind: "input",
    label: "메모",
    value: "",
    multiline: true,
  });
  const options = [
    { label: "첫째", value: "a" },
    { label: "둘째", value: "b" },
  ];
  expect(block(basic, "ChoicePicker", { options, value: ["b", "a"], variant: "multipleSelection" })).toEqual({
    kind: "choice",
    label: "선택",
    multiple: true,
    options,
    value: ["b", "a"],
  });
  expect(block(basic, "ChoicePicker", { options, value: ["a", "b"] })).toBeNull();
  expect(block(devbox, "Choice", { options, label: "방향", value: ["a"] })).toEqual({
    kind: "choice",
    multiple: false,
    label: "방향",
    options,
    value: ["a"],
  });
});

test("an unsupported catalog, a hidden instruction or an invalid selector falls back as a whole", () => {
  const event = { event: { name: "submit" } };
  for (const value of [
    block("https://elsewhere.invalid", "Text", { text: "x" }),
    block(basic, "Button", { child: "x", action: { ...event, url: "app://save" } }),
    block(basic, "Button", {
      child: "x",
      action: { event: { name: "submit", context: { secret: { "@call": "read" } } } },
    }),
    block(basic, "Button", {
      child: "x",
      action: { event: { name: "submit", context: { secret: { "@path": "/password" } } } },
    }),
    block(basic, "Button", { child: "x", action: { event: { name: "submit", context: [] } } }),
    block(basic, "Text", { text: "x", html: "<img>" }),
    block(basic, "Text", { text: "x", id: "__proto__" }),
    block(basic, "TextField", { label: "값", value: "hidden", variant: "obscured" }),
    block(basic, "CheckBox", { label: "a", value: "true" }),
    block(basic, "ChoicePicker", { options: [{ label: "a", value: "1" }], value: ["other"] }),
    block(basic, "ChoicePicker", {
      options: [
        { label: "a", value: "1" },
        { label: "b", value: "1" },
      ],
      value: [],
    }),
    block(basic, "List", { children: ["a", "a"] }),
    block(basic, "Column", { children: ["ok", "not/id"] }),
    block(basic, "Column", { children: [{ id: "inline" }] }),
    block(browser, "ActionBar", { actions: [{ kind: "draft", text: "foo" }] }),
    block(browser, "DataTable", { columns: ["a"], rows: [["b"]], onSelectAction: event }),
    block(devbox, "Table", { columns: ["a"], rows: [[{}]] }),
    block(devbox, "Progress", { label: "검사", value: -1, max: 10 }),
    block(devbox, "Progress", { label: "검사", value: 2, max: 1 }),
    block(devbox, "Checks", { items: [{ label: "검사", status: "success" }] }),
    block(devbox, "Callout", { text: "x", tone: "bad" }),
    block(ez, "EzDisplay", { block: { kind: "text", label: "x", expr: "run()" } }),
  ])
    expect(value).toBeNull();
});

test("Devbox labels and checks preserve evidence without making a task claim", () => {
  for (const [name, variant] of [
    ["Title", "title"],
    ["Description", "body"],
    ["Emphasis", "emphasis"],
  ]) {
    expect(block(devbox, name!, { text: "요약" })).toEqual({ kind: "text", variant, text: "요약" });
  }
  const items = [
    { label: "빌드", detail: "종료 코드 0", status: "passed" },
    { label: "윈도우", status: "unknown" },
  ];
  expect(block(devbox, "Checks", { items })).toEqual({ kind: "checks", items });
  expect(block(devbox, "Progress", { label: "검사", value: 0, max: 4 })).toEqual({
    kind: "progress",
    label: "검사",
    value: 0,
    max: 4,
  });
  const rows = [{ criterion: "파일", left: "1", right: "2", winner: "left" }];
  expect(block(devbox, "Comparison", { leftLabel: "A", rightLabel: "B", rows })).toEqual({
    kind: "comparison",
    leftLabel: "A",
    rightLabel: "B",
    rows,
  });
});

test("references are local, typed and bounded", () => {
  const file = { target: "file", value: "src/모델.ts", line: 8 };
  expect(block(devbox, "Reference", file)).toEqual({ kind: "reference", ...file });
  for (const target of ["task", "run"]) {
    expect(block(devbox, "Reference", { target, value: "run_23-A" })).toEqual({
      kind: "reference",
      target,
      value: "run_23-A",
    });
    expect(block(devbox, "Reference", { target, value: "a", line: 1 })).toBeNull();
    expect(block(devbox, "Reference", { target, value: "../a" })).toBeNull();
  }
  for (const value of [
    "/root",
    "../a",
    "src/../a",
    "src//a",
    ".git/config",
    "C:/root",
    "src\\a",
    "app://open",
    "src/\u202eabc",
  ]) {
    expect(block(devbox, "Reference", { ...file, value })).toBeNull();
  }
  for (const line of [0, 1.5, -1, Infinity, Number.MAX_SAFE_INTEGER]) {
    expect(block(devbox, "Reference", { ...file, line })).toBeNull();
  }
});

test("agent-browser tables, badges and steps use their source shapes without enabling browser actions", () => {
  expect(block(browser, "Badge", { text: "주의", tone: "ai" })).toEqual({
    kind: "callout",
    text: "주의",
    tone: "accent",
  });
  expect(block(browser, "DataTable", { columns: ["이름", "수"], rows: [["Alpha", 2]] })).toEqual({
    kind: "table",
    columns: ["이름", "수"],
    rows: [["Alpha", "2"]],
  });
  expect(block(browser, "KeyValue", { items: [{ label: "도구", value: "A", mono: true }] })).toMatchObject({
    kind: "table",
    rows: [["도구", "A"]],
  });
  expect(block(browser, "ProgressBar", { label: "진행", value: 5 })).toEqual({
    kind: "progress",
    label: "진행",
    value: 5,
    max: 100,
  });
  expect(block(browser, "Checklist", { items: [{ label: "문서" }] })).toEqual({
    kind: "checklist",
    items: [{ label: "문서", checked: false }],
  });
  expect(
    block(browser, "StepList", {
      steps: [
        { label: "컴파일", status: "completed" },
        { label: "검사", status: "error" },
      ],
    }),
  ).toEqual({
    kind: "checks",
    items: [
      { label: "컴파일", status: "passed" },
      { label: "검사", status: "failed" },
    ],
  });
});

test("ez-code uses string form fields, review text and resolved display blocks", () => {
  expect(block(ez, "Text", { text: "결과", variant: "h3" })).toEqual({
    kind: "text",
    variant: "heading",
    text: "결과",
  });
  expect(
    block(ez, "EzChoice", { field: "agree", label: "동의", options: [], type: "checkbox", value: "false" }),
  ).toEqual({ kind: "checkbox", label: "동의", value: false });
  expect(
    block(ez, "EzChoice", { field: "build", label: "대상", options: ["a", "b"], type: "multiselect", value: "a, b" }),
  ).toMatchObject({ kind: "choice", multiple: true, value: ["a", "b"] });
  expect(block(ez, "EzDisplay", { block: { kind: "metric", label: "결과", text: "완료", tone: "good" } })).toEqual({
    kind: "callout",
    title: "결과",
    text: "완료",
    tone: "success",
  });
  expect(
    block(ez, "EzDisplay", {
      block: { kind: "comparison", label: "변경 파일 수", points: [{ label: "A", value: 3 }] },
    }),
  ).toMatchObject({ kind: "table", title: "변경 파일 수", rows: [["A", "3"]] });
  expect(
    block(ez, "EzDisplay", { block: { kind: "checklist", label: "검사", items: [{ label: "코드", done: true }] } }),
  ).toEqual({ kind: "checklist", title: "검사", items: [{ label: "코드", checked: true }] });
  expect(block(ez, "EzTable", { columns: ["검사"], rows: [["확인"]] })).toEqual({
    kind: "table",
    columns: ["검사"],
    rows: [["확인"]],
  });
});

test("bounds reject overlong or ragged data instead of discarding rows", () => {
  expect(block(ez, "EzTable", { columns: ["a"], rows: Array(81).fill(["b"]) })).toBeNull();
  expect(block(browser, "DataTable", { columns: ["a"], rows: Array(201).fill(["b"]) })).toBeNull();
  expect(block(browser, "DataTable", { columns: ["a", "b"], rows: [["b"]] })).toBeNull();
  expect(block(devbox, "Table", { columns: ["a"], rows: [["one", "two"]] })).toBeNull();
  expect(block(browser, "Checklist", { items: [{ label: "a", checked: "false" }] })).toBeNull();
});
