import { advance, fixture, warnings } from "./ime-view-fixture";

// Chromium's order when the focus moves: the composition ends, then the textarea blurs, in one turn.
test("moving the focus during a composition sends the text to the shell it started in", async () => {
  const f = await fixture(false, false, true);
  f.start("한");
  await advance();
  f.end("한");
  f.otherArea().focus();
  await advance();
  expect(f.writes).toEqual([["한"], []]);
  expect(f.area.value).toBe("");
  expect(warnings()).toEqual([]);
});
test.each([
  { typed: "", sent: ["한"] },
  { typed: "2", sent: ["한", "2"] },
])("a blur right after a 229 key is not read as a backspace (typed '$typed')", async ({ typed, sent }) => {
  const f = await fixture();
  f.start("한");
  await advance();
  f.end("한");
  await advance();
  f.processKey(typed);
  f.area.blur();
  await advance();
  expect(f.writes).toEqual([sent]);
  expect(f.area.value).toBe("");
});
test("a composition started as soon as the focus returns keeps both syllables in order", async () => {
  const f = await fixture();
  f.start("한");
  await advance();
  f.end("한");
  f.area.blur();
  f.area.focus();
  f.start("글");
  await advance();
  // The field is not emptied under the composition in progress.
  expect(f.area.value).toBe("한글");
  f.end("글");
  await advance();
  expect(f.writes).toEqual([["한", "글"]]);
  expect(f.area.value).toBe("");
  expect(warnings()).toEqual([]);
});
test("a composition that ends empty sends nothing when the focus moves", async () => {
  const f = await fixture();
  f.start("");
  f.end("");
  f.area.blur();
  await advance();
  expect(f.writes).toEqual([[]]);
  expect(warnings()).toEqual([]);
});
