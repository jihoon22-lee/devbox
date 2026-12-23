import { createEvent, fireEvent } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { refuseFileDrops } from "./fileDrop";

const events = ["dragEnter", "dragOver", "drop"] as const;
let stop: () => void;

beforeEach(() => {
  document.body.innerHTML = `
    <main>본문</main>
    <textarea></textarea>
    <input />
    <input type="search" />
    <input type="checkbox" />
    <textarea id="read-only-area" readonly></textarea>
    <input id="read-only-input" readonly />
    <textarea id="disabled-area" disabled></textarea>
    <input id="disabled-input" disabled />
    <fieldset disabled><input id="fieldset-input" /></fieldset>
    <div contenteditable="true"><span>편집기</span></div>
    <div contenteditable="false">읽기 전용</div>
    <div data-file-drop><p>받는 곳</p></div>`;
  stop = refuseFileDrops(window);
});
afterEach(() => {
  stop();
  document.body.innerHTML = "";
});

function drag(selector: string, type: (typeof events)[number], types: string[]) {
  const target = document.querySelector(selector)!;
  const dataTransfer = { types, dropEffect: "copy" };
  const inner = vi.fn();
  target.addEventListener(type.toLowerCase(), inner);
  const event = createEvent[type](target, { dataTransfer });
  fireEvent(target, event);
  target.removeEventListener(type.toLowerCase(), inner);
  return { refused: event.defaultPrevented, reached: inner.mock.calls.length === 1, effect: dataTransfer.dropEffect };
}

const refused = { refused: true, reached: false, effect: "none" };
const passed = { refused: false, reached: true, effect: "copy" };

test.each(events)("%s: refuses files before any inner handler sees them", (type) => {
  for (const selector of ["main", "textarea", "input", "[contenteditable=true] span"]) {
    expect(drag(selector, type, ["Files"])).toEqual(refused);
  }
});

test.each(events)("%s: leaves a drag of the page alone", (type) => {
  expect(drag("main", type, ["application/x-devbox-note"])).toEqual(passed);
  expect(drag("main", type, ["text/plain"])).toEqual(passed);
});

test.each(events)("%s: leaves files to an element that takes them", (type) => {
  expect(drag("[data-file-drop] p", type, ["Files"])).toEqual(passed);
  expect(drag("[data-file-drop]", type, ["text/uri-list"])).toEqual(passed);
});

test.each(events)("%s: refuses a link except where text can be typed", (type) => {
  const types = ["text/plain", "text/uri-list"];
  expect(drag("main", type, types)).toEqual(refused);
  expect(drag("[contenteditable=false]", type, types)).toEqual(refused);
  expect(drag("[type=checkbox]", type, types)).toEqual(refused);
  for (const selector of ["textarea", "input", "[type=search]", "[contenteditable=true] span"]) {
    expect(drag(selector, type, types)).toEqual(passed);
  }
});

test.each(events)("%s: refuses a link on a field that cannot be edited", (type) => {
  const types = ["text/uri-list"];
  for (const id of ["read-only-area", "read-only-input", "disabled-area", "disabled-input", "fieldset-input"]) {
    expect(drag(`#${id}`, type, types), id).toEqual(refused);
  }
});

test("stops refusing once removed", () => {
  stop();
  expect(drag("main", "drop", ["Files"])).toEqual(passed);
});
