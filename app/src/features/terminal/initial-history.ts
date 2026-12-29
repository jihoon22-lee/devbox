import type { Terminal } from "@xterm/xterm";
import type { TerminalSink } from "./link";

// Check the live grid, even if the user has scrolled back. A literal space
// counts as content, and a resize can leave cells past the visible columns.
function blankAtHome(term: Terminal) {
  const buffer = term.buffer.active;
  if (term.modes.originMode || buffer.cursorX !== 0 || buffer.cursorY !== 0) return false;
  const cell = buffer.getNullCell();
  for (let row = 0; row < term.rows; row++) {
    const line = buffer.getLine(buffer.baseY + row);
    if (!line) return false;
    for (let col = 0; col < line.length; col++) {
      if (line.getCell(col, cell)?.getChars() !== "") return false;
    }
  }
  return true;
}

/** The first tmux redraw must not erase history left in a resized viewport. */
export function preserveInitialHistory(term: Terminal) {
  let armed = true;
  let deferred = false;
  let disposed = false;
  const disable = () => {
    deferred = false;
    if (!disposed && term.options.scrollOnEraseInDisplay) term.options.scrollOnEraseInDisplay = false;
  };
  // Selective erases share xterm's option. If one follows in the same write,
  // restore the pending mode before its normal handler reads it.
  const selective = term.parser.registerCsiHandler({ prefix: "?", final: "J" }, (params) => {
    if (deferred && params[0] === 2) {
      deferred = false;
      term.options.scrollOnEraseInDisplay = true;
    }
    return false;
  });
  const parser = term.parser.registerCsiHandler({ final: "J" }, (params) => {
    const initialErase = armed && params[0] === 2;
    if (params[0] === 2) armed = false;
    // With no content to scroll, xterm 6 only refreshes the rows here.
    // Toggling the option would rebuild the DOM renderer's stylesheet twice.
    deferred = initialErase && blankAtHome(term);
    if (deferred) {
      term.refresh(0, term.rows - 1);
      return true;
    }
    // Returning false continues xterm's built-in erase, which uses its current
    // viewport size. A second erase in the same write must clear normally.
    term.options.scrollOnEraseInDisplay = initialErase;
    return false;
  });
  return {
    written: disable,
    reset() {
      disable();
      armed = true;
    },
    dispose() {
      disable();
      disposed = true;
      selective.dispose();
      parser.dispose();
    },
  };
}

export function terminalSink(term: Terminal): TerminalSink & { readonly writing: boolean; dispose(): void } {
  const history = preserveInitialHistory(term);
  let hasOutput = false;
  let pending = 0;
  return {
    get writing() {
      return pending > 0;
    },
    write(bytes, done) {
      hasOutput = true;
      pending++;
      term.write(bytes, () => {
        pending--;
        history.written();
        done();
      });
    },
    reset() {
      if (!hasOutput) return;
      // xterm.reset() alone leaves queued writes, partial UTF-8 and escape
      // sequences intact. Queue CAN then RIS behind the old bytes and wait
      // for the parser before accepting any output from the next attachment.
      return new Promise<void>((resolve) => {
        term.write(Uint8Array.of(0x18, 0x1b, 0x63), () => {
          history.reset();
          resolve();
        });
      });
    },
    resize: (cols, rows) => term.resize(cols, rows),
    dispose: history.dispose,
  };
}
