// Register module mocks before loading the terminal view.

import { fireEvent, render } from "@testing-library/react";
import { advance, fixture } from "../features/terminal/ime-view-fixture";
import { PaneCommands } from "./PaneCommands";
import { resetWorkbench } from "./store";

beforeEach(() => resetWorkbench());

test("the pane keys leave the program its own keys byte for byte, and take only theirs", async () => {
  const { area, writes } = await fixture();
  render(<PaneCommands kinds={{}} />);
  const sent = () => writes[0]!.splice(0).join("");
  const press = async (init: KeyboardEventInit) => {
    fireEvent.keyDown(area, init);
    await advance();
    return sent();
  };
  sent();
  // The program's: htop and mc use F6, a shell moves by words with Alt.
  expect(await press({ key: "F6", code: "F6", keyCode: 117 })).toBe("\x1b[17~");
  expect(await press({ key: "F6", code: "F6", keyCode: 117, shiftKey: true })).toBe("\x1b[17;2~");
  expect(await press({ key: "ArrowLeft", code: "ArrowLeft", keyCode: 37, altKey: true })).toBe("\x1b[1;3D");
  // The app's.
  expect(await press({ key: "Tab", code: "Tab", keyCode: 9, ctrlKey: true })).toBe("");
  expect(await press({ key: "PageDown", code: "PageDown", keyCode: 34, ctrlKey: true })).toBe("");
  expect(await press({ key: "ArrowRight", code: "ArrowRight", keyCode: 39, ctrlKey: true, altKey: true })).toBe("");
  expect(await press({ key: "F6", code: "F6", keyCode: 117, ctrlKey: true })).toBe("");
});
