import { shown } from "./unseen";

test.each([
  ["a line feed and a tab", "a\nb\tc", "a\\u{a}b\\u{9}c"],
  ["what turns the words around", "a\u202eb", "a\\u{202e}b"],
  ["a filler that looks like a space", "a\u3164b", "a\\u{3164}b"],
  ["a joiner between letters", "a\u200db", "a\\u{200d}b"],
  ["a picture that is joined from two", "\u{1F469}\u200d\u{1F4BB} 넓게", "\u{1F469}\u200d\u{1F4BB} 넓게"],
  ["a name as others are", "빌드 고치기 #1", "빌드 고치기 #1"],
])("a name is shown with all that is in it: %s", (_, name, drawn) => {
  expect(shown(name)).toBe(drawn);
});
