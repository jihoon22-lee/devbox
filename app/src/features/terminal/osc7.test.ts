// @vitest-environment node
import { Terminal } from "@xterm/xterm";
import { expect, it } from "vitest";

// The daemon confirms folders, so the app registers nothing for OSC 7: xterm must drop it by itself.
it.each(["\x07", "\x1b\\"])("a printed OSC 7 leaves the screen as it was (terminator %j)", async (end) => {
  const terminal = new Terminal({ cols: 80, rows: 4, allowProposedApi: true });
  await new Promise<void>((done) => terminal.write(`before \x1b]7;file://host/tmp/x${end}after`, done));
  expect(terminal.buffer.active.getLine(0)?.translateToString(true)).toBe("before after");
  terminal.dispose();
});
