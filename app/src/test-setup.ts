import "@testing-library/jest-dom/vitest";
import { afterEach, vi } from "vitest";

afterEach(() => vi.restoreAllMocks());

// jsdom lays nothing out and has no such method. An editor (CodeMirror) measures its text with it.
if (typeof Range !== "undefined" && !Range.prototype.getClientRects)
  Object.defineProperty(Range.prototype, "getClientRects", {
    configurable: true,
    writable: true,
    value: () => [],
  });
