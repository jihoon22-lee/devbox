import { beforeEach, expect, test } from "vitest";
import { type Place, readPlace, savePlace } from "./places";

const MAIN = "devbox.chatPlaces";
const POPOUT = "devbox.chatPlaces.popout";
const place = (position: number, atMs = position): Place => ({ position, offset: 3, last: 900, atMs });

beforeEach(() => localStorage.clear());

test("a place is kept for its task and its kind of window", () => {
  savePlace("a", false, { ...place(7), chunk: 2 });
  savePlace("a", true, place(9));
  expect(readPlace("a", false)).toEqual({ position: 7, chunk: 2, offset: 3, last: 900, atMs: 7 });
  expect(readPlace("a", true)).toEqual(place(9));
  expect(readPlace("b", false)).toBeUndefined();
  expect(Object.keys(localStorage).sort()).toEqual([MAIN, POPOUT]);
});

test("a reader at the end has none", () => {
  savePlace("a", false, place(7));
  savePlace("b", false, place(8));
  savePlace("a", false, undefined);
  expect(readPlace("a", false)).toBeUndefined();
  expect(readPlace("b", false)).toEqual(place(8));
});

test("a place in unformatted text keeps only the numeric offset and ignores broken values", () => {
  const raw = { ...place(7), source: 0 };
  savePlace("raw", false, raw);
  expect(readPlace("raw", false)).toEqual(raw);
  for (const source of [-1, 1.5, null, "100", Number.MAX_SAFE_INTEGER + 1]) {
    localStorage.setItem(MAIN, JSON.stringify({ raw: { ...raw, source }, old: place(2) }));
    expect(readPlace("raw", false)).toBeUndefined();
    expect(readPlace("old", false)).toEqual(place(2));
  }
});

test.each([-2, 0.5, null, "2", Number.MAX_SAFE_INTEGER + 1])("rejects an invalid saved chunk index %s", (chunk) => {
  const valid = { ...place(2), chunk: 0, offset: 3.5 };
  localStorage.setItem(MAIN, JSON.stringify({ broken: { ...place(7), chunk }, valid }));
  expect(readPlace("broken", false)).toBeUndefined();
  expect(readPlace("valid", false)).toEqual(valid);
});

test("the 101st task lets the oldest go", () => {
  // Not the first one written.
  savePlace("old", false, place(1, 0));
  for (let i = 1; i <= 99; i++) savePlace(`t${i}`, false, place(i, i));
  expect(readPlace("old", false)).toBeDefined();
  savePlace("old", false, place(1, 1000));
  savePlace("new", false, place(1, 1001));
  expect(readPlace("t1", false)).toBeUndefined();
  for (const task of ["old", "t2", "t99", "new"]) expect(readPlace(task, false)).toBeDefined();
});

test("two popout windows keep each other's place", () => {
  // Each window has its own copy of this module; the storage is all they share.
  savePlace("a", true, place(1));
  const other = JSON.parse(localStorage.getItem(POPOUT)!);
  localStorage.setItem(POPOUT, JSON.stringify({ ...other, b: place(2) }));
  savePlace("a", true, place(3));
  expect(readPlace("a", true)).toEqual(place(3));
  expect(readPlace("b", true)).toEqual(place(2));
  savePlace("a", true, undefined);
  expect(readPlace("b", true)).toEqual(place(2));
});

test.each(["{", "null", "[]", '"x"', '{"a":null}', '{"a":{"position":"1","offset":0,"last":1,"atMs":1}}'])(
  "broken storage is empty: %s",
  (stored) => {
    localStorage.setItem(MAIN, stored);
    expect(readPlace("a", false)).toBeUndefined();
    savePlace("a", false, place(4));
    expect(readPlace("a", false)).toEqual(place(4));
  },
);
