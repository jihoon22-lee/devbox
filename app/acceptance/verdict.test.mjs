import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { verdict } from "./verdict.mjs";

function run(t, ...files) {
  const dir = mkdtempSync(join(tmpdir(), "verdict-"));
  t.after(() => rmSync(dir, { recursive: true }));
  files.forEach((file, i) => writeFileSync(join(dir, i + ".json"), JSON.stringify(file)));
  return verdict(dir);
}
function sample(id = "tab-shell", sha = "a".repeat(40)) {
  const sets = [0, 70, 40].map((n, set) => ({
    set,
    load: [12, 11],
    p95: 999,
    samples: Array.from({ length: 30 }, (_, index) => ({ index, ms: n + 30 - index })),
  }));
  return { sha, run: "test", rows: { [id]: { sets } } };
}
test("empty folder lists missing measurements", (t) => {
  const table = run(t);
  assert.ok(table.length >= 17);
  assert.ok(table.every((row) => row.status === "NOT_RUN"));
});
test("recomputes nearest ranks, takes the middle set statistic and keeps busy samples", (t) => {
  const file = sample();
  const row = () => run(t, file).find((r) => r.name === "tab-shell");
  assert.equal(row().p50, 55);
  assert.equal(row().p95, 69);
  assert.equal(row().status, "PASS");
  for (const set of file.rows["tab-shell"].sets) for (const s of set.samples) s.ms += 40;
  assert.equal(row().status, "FAIL");
  assert.equal(run(t, sample("commands-1000")).find((r) => r.name === "commands-1000").status, "observed");
});
test("rejects missing, duplicate or invalid samples and incomplete sets", (t) => {
  for (const corrupt of [
    (sets) => sets.pop(),
    (sets) => sets[0].samples.pop(),
    (sets) => {
      sets[0].samples[1].index = 0;
    },
    (sets) => {
      sets[2].set = 0;
    },
    (sets) => {
      sets[0].samples[0].ms = null;
    },
    (sets) => {
      sets[0].samples[0].ms = -1;
    },
  ]) {
    const file = sample();
    corrupt(file.rows["tab-shell"].sets);
    assert.equal(run(t, file).find((r) => r.name === "tab-shell").status, "NOT_RUN");
  }
});
test("never merges repeated rows or different revisions", (t) => {
  assert.throws(() => run(t, sample(), sample()), /duplicate/);
  assert.throws(() => run(t, sample(), sample("tab-log", "b".repeat(40))), /SHA/);
});

test("does not pass a sample from an interrupted test or failed cleanup", (t) => {
  const file = { ...sample(), testId: "tabs" };
  const result = { ...file, rows: {}, interruptions: 1 };
  assert.equal(run(t, file, result).find((r) => r.name === "tab-shell").status, "NOT_RUN");
  assert.equal(
    run(t, file, { ...result, interruptions: 0, failures: 1 }).find((r) => r.name === "tab-shell").status,
    "FAIL",
  );
});
