import values from "../../../../../crates/notes/tests/fixtures/cell-values.json";
import type { CellValue, FieldType } from "../../../rpc/gen/rpc";
import { readInput } from "./cellInput";

const field = (type: FieldType) => ({
  type,
  key: "state",
  name: "상태",
  options: [
    { value: "todo", name: "할 일" },
    { value: "done", name: "완료" },
  ],
});
test.each(values as [FieldType, CellValue, boolean | null][])("cell_types %s %j", (kind, text, expected) => {
  const got = readInput(field(kind), text);
  if (expected === null) expect(got).toEqual({ value: null });
  else expect("value" in got).toBe(expected);
});
test("text limits count characters and normalize pasted line breaks", () => {
  const text = "😀".repeat(1000);
  expect(readInput(field("text"), text)).toEqual({ value: text });
  expect(readInput(field("text"), text + "한")).toEqual({ problem: "1,000자까지 적을 수 있습니다." });
  expect(readInput(field("url"), "a\r\nb")).toEqual({ value: "a\nb" });
  expect(readInput(field("multi"), ["todo", "todo"])).toEqual({ value: ["todo"] });
});
