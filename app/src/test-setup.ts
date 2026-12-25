import "@testing-library/jest-dom/vitest";
// Not the plain entry: that one sets up a clean-up as well, which is for the tests that import it.
import { configure } from "@testing-library/react/pure";
import { afterEach, vi } from "vitest";

// On a busy PC what a test waits for often takes longer than the usual second.
configure({ asyncUtilTimeout: 5000 });
afterEach(() => vi.restoreAllMocks());

// jsdom lays nothing out and has no such method. An editor (CodeMirror) measures its text with it.
if (typeof Range !== "undefined" && !Range.prototype.getClientRects)
  Object.defineProperty(Range.prototype, "getClientRects", {
    configurable: true,
    writable: true,
    value: () => [],
  });
