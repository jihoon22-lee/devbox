import { visibleTrustText } from "./visibleTrustText";

test.each([
  ["a direction override", "a\u202eb", "a\\u202Eb"],
  ["a zero-width space", "a\u200bb", "a\\u200Bb"],
  ["a blank Hangul letter", "a\u3164b", "a\\u3164b"],
  ["a no-break space", "a\u00a0b", "a\\u00A0b"],
  ["an ideographic space", "a\u3000b", "a\\u3000b"],
  ["a line separator", "a\u2028b", "a\\u2028b"],
  ["a carriage return", "a\rb", "a\\u000Db"],
  ["a tag outside the first plane", "a\u{e0041}b", "a\\uDB40\\uDC41b"],
  ["a backslash", "a\\b", "a\\\\b"],
])("%s is shown", (_, value, shown) => {
  expect(visibleTrustText(value)).toBe(shown);
});

test("what can be seen stays as it is", () => {
  const value = "한글 é 😀 a  b\tc\nd";
  expect(visibleTrustText(value)).toBe(value);
});
