import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, test } from "vitest";
import { defaultDefinition } from "./defaultDefinition";
import { creationId, validId } from "./ids";

const fixtures = resolve(__dirname, "../../../../../crates/notes/tests/fixtures");
test("the default definition is byte for byte the daemon fixture except for its ID", () => {
  const text = readFileSync(resolve(fixtures, "default-definition.txt"), "utf8");
  expect(defaultDefinition("ops")).toBe(text);
  expect(defaultDefinition("점검")).toBe(text.replace('"ops"', '"점검"'));
});
test("creation IDs follow the shared names, including the Unicode length limit", () => {
  const cases: { name: string; id: string }[] = JSON.parse(readFileSync(resolve(fixtures, "ids.json"), "utf8"));
  for (const { name, id } of cases) {
    expect(creationId(name, "db")).toBe(id || "db");
    expect(validId(creationId(name, "row"))).toBe(true);
  }
  for (const id of ["", "_a", "-a", "a b", "a/", "a".repeat(65)]) expect(validId(id)).toBe(false);
});
