import type { Block } from "./model";
import { type Edits, selectionText } from "./selection";

const blocks = new Map<string, Block>([
  ["draft", { kind: "input", label: "선택", value: "미선택" }],
  [
    "level",
    {
      kind: "choice",
      label: "단계",
      options: [
        { label: "첫째", value: "a" },
        { label: "둘째", value: "b" },
      ],
      value: ["b"],
      multiple: false,
    },
  ],
  ["flag", { kind: "checkbox", value: true, label: "사용" }],
  ["note", { kind: "text", text: "참고용 전용", variant: "body" }],
]);

test("only includes edited or explicitly checked inputs in display order, never the model, labels or hidden fields", () => {
  const edits: Edits = new Map();
  expect(selectionText(blocks, edits)).toBeNull();
  edits.set("flag", { value: false, include: true });
  edits.set("level", { value: ["a"], include: true });
  edits.set("draft", { value: "제외", include: false });
  edits.set("note", { value: "거부", include: true });
  expect(JSON.parse(selectionText(blocks, edits, "submit")!)).toEqual({
    event: "submit",
    fields: [
      { id: "level", value: ["a"] },
      { id: "flag", value: false },
    ],
  });
  expect(selectionText(blocks, new Map(), "submit")).toContain("submit");
});
