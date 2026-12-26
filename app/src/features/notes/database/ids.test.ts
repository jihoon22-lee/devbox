import ids from "../../../../../crates/notes/tests/fixtures/ids.json";
import { freeId, proposeId, validKey } from "./ids";

test.each(ids)("the daemon's proposal for $name", ({ name, id, key }) => {
  expect(proposeId(name, false)).toBe(id);
  expect(proposeId(name, true)).toBe(key);
});
test("the suffix uses the remaining code points even for a fallback", () => {
  expect(freeId("", "field", new Set(["field", "field-2"]))).toBe("field-3");
  const long = "𐐀".repeat(64);
  expect(freeId(long, "view", new Set([long]))).toBe("𐐀".repeat(62) + "-2");
  expect(validKey("devbox-x")).toBe(false);
  expect(validKey("yes")).toBe(false);
  expect(validKey("분류_")).toBe(true);
});
