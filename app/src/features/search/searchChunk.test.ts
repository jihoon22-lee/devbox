import { expect, test } from "vitest";
import { readSearchChunk } from "./searchChunk";

const hit = { root: "vault", path: "a.md", title: "노트", line: null, snippet: "본문", rangesUtf16: [[0, 2]] };
const read = (fields: object) =>
  readSearchChunk(
    JSON.stringify({ scope: "notes", rev: "1", done: true, truncated: false, items: [{ ...hit, ...fields }] }),
  );

test("accepts answers with and without places", () => {
  expect(read({}).items).toEqual([hit]);
  const fields = { titleRangesUtf16: [[0, 2]], found: { atUtf16: 0, text: "본문" } };
  expect(read(fields).items).toEqual([{ ...hit, ...fields }]);
  expect(read({ columnUtf16: 4 }).items[0]?.columnUtf16).toBe(4);
});

const withWarnings = (warnings: unknown) =>
  readSearchChunk(JSON.stringify({ scope: "code", rev: "2", done: true, truncated: false, items: [], warnings }));

test("accepts legacy chunks and multiple warnings for one scope", () => {
  expect(withWarnings(undefined).warnings).toBeUndefined();
  const warnings = ["listingUnavailable", "scanIncomplete"];
  expect(withWarnings(warnings).warnings).toEqual(warnings);
});

test.each([null, "scanIncomplete", ["unknown"], ["indexUnavailable", null], [{}]].map((warnings) => ({ warnings })))(
  "rejects malformed search warnings %j",
  ({ warnings }) => {
    expect(() => withWarnings(warnings)).toThrow("invalid search chunk");
  },
);

test.each([
  { titleRangesUtf16: [[0, 3]] },
  { titleRangesUtf16: [[1, 0]] },
  { found: { atUtf16: -1, text: "본문" } },
  { found: { atUtf16: 0, text: "" } },
  { found: null },
  { columnUtf16: -1 },
  { columnUtf16: 0.5 },
])("rejects invalid places %j", (fields) => {
  expect(() => read(fields)).toThrow("invalid search result");
});
