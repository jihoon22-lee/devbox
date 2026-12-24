import type { ChatField } from "../../../rpc/gen/rpc";
import { firstValues, missing, toAnswer, toDraft } from "./answer";

const field = (name: string, over: Partial<ChatField> = {}): ChatField => ({
  name,
  label: name.toUpperCase(),
  kind: "text",
  options: [],
  preset: [],
  required: false,
  other: false,
  secret: false,
  ...over,
});
const options = [
  { value: "red", label: "빨강" },
  { value: "blue", label: "파랑" },
];

test("the first values are the preset ones", () => {
  const fields = [field("colors", { kind: "many", options, preset: ["red", "blue"] }), field("name")];
  expect(firstValues(fields)).toEqual({ colors: ["red", "blue"], name: [] });
  expect(toAnswer(fields, firstValues(fields))).toEqual({
    type: "fields",
    fields: [
      { name: "colors", values: ["red", "blue"] },
      { name: "name", values: [] },
    ],
  });
});

test("a value typed beside the options goes as it is", () => {
  const fields = [field("color", { kind: "one", options, other: true, label: "색" })];
  expect(toAnswer(fields, { color: ["연두 "] })).toEqual({
    type: "fields",
    fields: [{ name: "color", values: ["연두 "] }],
  });
  expect(toDraft(fields, { color: ["연두 "] })).toBe("색: 연두 ");
});

test("an empty required field is named", () => {
  const fields = [field("note"), field("color", { kind: "one", options, required: true })];
  expect(missing(fields, {})).toBe("color");
  expect(missing(fields, { color: [""] })).toBe("color");
  expect(missing(fields, { color: ["red"] })).toBeUndefined();
  // An option may itself be the empty string.
  const none = [field("flag", { kind: "one", options: [{ value: "", label: "없음" }], required: true })];
  expect(missing(none, { flag: [""] })).toBeUndefined();
  expect(toAnswer(none, { flag: [""] })).toEqual({ type: "fields", fields: [{ name: "flag", values: [""] }] });
});

test("a date keeps its shape and a number loses the spaces around it", () => {
  const fields = [field("day", { kind: "date" }), field("count", { kind: "number" })];
  expect(toAnswer(fields, { day: ["2026-12-24"], count: [" 3 "] })).toEqual({
    type: "fields",
    fields: [
      { name: "day", values: ["2026-12-24"] },
      { name: "count", values: ["3"] },
    ],
  });
});

test("the draft names labels and leaves a secret out", () => {
  const fields = [
    field("q1", { kind: "many", options, label: "색" }),
    field("q2", { label: "" }),
    field("key", { secret: true }),
  ];
  expect(toDraft(fields, { q1: ["red", "blue"], q2: ["그대로"], key: ["s3cret-value"] })).toBe(
    "색: 빨강, 파랑\nq2: 그대로",
  );
});
