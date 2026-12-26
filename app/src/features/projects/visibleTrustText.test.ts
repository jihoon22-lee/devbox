import { visibleTrustText } from "./visibleTrustText";

test.each([
  ["a direction override", "a\u202eb", "a\\u202Eb"],
  ["a zero-width space", "a\u200bb", "a\\u200Bb"],
  ["a blank Hangul letter", "a\u3164b", "a\\u3164b"],
  ["its half-width form", "a\uffa0b", "a\\uFFA0b"],
  ["a blank first Hangul sound", "a\u115fb", "a\\u115Fb"],
  ["a blank middle Hangul sound", "a\u1160b", "a\\u1160b"],
  ["a blank Braille cell", "a\u2800b", "a\\u2800b"],
  ["a note without a head", "a\u{1d159}b", "a\\uD834\\uDD59b"],
  ["a blank hieroglyph", "a\u{13441}\u{13442}b", "a\\uD80D\\uDC41\\uD80D\\uDC42b"],
  [
    "a joiner that no category tells",
    "a\u2d7f\u{1107f}\u{13440}\u{16fe4}b",
    "a\\u2D7F\\uD804\\uDC7F\\uD80D\\uDC40\\uD81B\\uDFE4b",
  ],
  ["the place of an object", "a\ufffcb", "a\\uFFFCb"],
  ["a private character, which is what its font makes of it", "a\ue000b", "a\\uE000b"],
  ["one that is not assigned", "a\u0378b", "a\\u0378b"],
  ["half a character", "a\ud800b", "a\\uD800b"],
  ["a no-break space", "a\u00a0b", "a\\u00A0b"],
  ["an ideographic space", "a\u3000b", "a\\u3000b"],
  ["a line separator", "a\u2028b", "a\\u2028b"],
  ["a carriage return", "a\rb", "a\\u000Db"],
  ["a tag outside the first plane", "a\u{e0041}b", "a\\uDB40\\uDC41b"],
  ["a backslash", "a\\b", "a\\\\b"],
  ["a blank at the end", "a ", "a\\u0020"],
  ["blanks and a tab at the end of a line", "a \t \nb\t", "a\\u0020\\u0009\\u0020\nb\\u0009"],
  ["a line of blanks alone", "a\n  \nb", "a\n\\u0020\\u0020\nb"],
])("%s is shown", (_, value, shown) => {
  expect(visibleTrustText(value)).toBe(shown);
});

test("what can be seen stays as it is", () => {
  const value = "한글 é 😀 a  b\tc\n\t  d\n";
  expect(visibleTrustText(value)).toBe(value);
});

test("a long run of blanks inside a line takes no time", () => {
  const value = `a${" ".repeat(200_000)}b`;
  const started = performance.now();
  expect(visibleTrustText(value)).toBe(value);
  expect(performance.now() - started).toBeLessThan(1_000);
});
