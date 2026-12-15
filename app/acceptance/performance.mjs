import assert from "node:assert/strict";
import { performance } from "node:perf_hooks";
import { logLocations } from "../src/features/runs/logLocations.ts";
import { detectIndent } from "../src/features/source/editor/languages.ts";

function measure(run, expected) {
  const times = [];
  for (let i = 0; i < 115; i++) {
    const start = performance.now();
    const result = run();
    const elapsed = performance.now() - start;
    assert.equal(result, expected);
    if (i >= 15) times.push(elapsed);
  }
  return times;
}

const document = `    ${"x".repeat(35)}\n`.repeat(100_000);
const line = "a".repeat(32_768);
const measurements = {
  indent100k: measure(() => detectIndent(document), "    "),
  log32KiB: measure(() => Array.from(logLocations(line)).length, 0),
};
console.log("devbox-metric", JSON.stringify(measurements));
