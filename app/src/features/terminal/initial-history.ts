import type { Terminal } from "@xterm/xterm";
import type { TerminalSink } from "./link";

/** The first tmux redraw must not erase history left in a resized viewport. */
export function preserveInitialHistory(term: Terminal) {
  let armed = true;
  let disposed = false;
  const disable = () => {
    if (!disposed && term.options.scrollOnEraseInDisplay) term.options.scrollOnEraseInDisplay = false;
  };
  const parser = term.parser.registerCsiHandler({ final: "J" }, (params) => {
    const initialErase = armed && params[0] === 2;
    if (params[0] === 2) armed = false;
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
