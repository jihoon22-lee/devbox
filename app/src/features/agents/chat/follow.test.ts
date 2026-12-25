import { expect, test } from "vitest";
import { endTop, follows, type Scroll } from "./follow";

const at = (top: number, height = 1000, view = 200): Scroll => ({ top, height, view });

test("a move up in a list of the same height stops the following", () => {
  expect(follows(true, at(800), at(700))).toBe(false);
  expect(follows(false, at(700), at(600))).toBe(false);
});

test("a move up that comes from a lower list does not", () => {
  expect(follows(true, at(800), at(600, 800))).toBe(true);
  // The box itself became higher: the composer gave back some of its height.
  expect(follows(true, at(800), at(700, 1000, 300))).toBe(true);
});

test("the rounding of a scaled display is no move", () => {
  expect(follows(true, at(800.4), at(800))).toBe(true);
});

test("a move down to within 24px of the end starts it", () => {
  expect(follows(false, at(700), at(776))).toBe(true);
  expect(follows(false, at(700), at(775))).toBe(false);
  expect(follows(true, at(700), at(720))).toBe(true);
});

test("standing near the end, or moving up there, does not start it", () => {
  expect(follows(false, at(790), at(790))).toBe(false);
  expect(follows(false, at(800), at(790))).toBe(false);
});

test("without a card the end is the end", () => {
  expect(endTop(at(300))).toBe(800);
  expect(endTop(at(0, 100))).toBe(0);
});

test("a card that fits is shown whole", () => {
  expect(endTop(at(300), { top: 500, bottom: 600 })).toBe(400);
  // Its end is near the end of the list.
  expect(endTop(at(300), { top: 900, bottom: 1000 })).toBe(800);
});

test("a card higher than the view shows its beginning", () => {
  expect(endTop(at(300), { top: 500, bottom: 900 })).toBe(500);
});

test("nothing goes back up to a card that was passed", () => {
  expect(endTop(at(450), { top: 500, bottom: 600 })).toBe(450);
  expect(endTop(at(650), { top: 500, bottom: 600 })).toBe(650);
});
